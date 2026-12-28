//! Builds and signs the `EnvioDTE` or `EnvioBOLETA` of an envelope.

use std::collections::BTreeMap;
use std::fmt::Write;

use laracrust_rut::Rut;
use laravel::db;
use laravel::model::{create, update};
use serde_json::Value;

use super::receipt;
use crate::certificate::DigitalCertificate;
use crate::config::DteConfig;
use crate::contracts::CertificateResolver;
use crate::encoding::format_sii_timestamp;
use crate::enums::{DteStatus, EnvelopeStatus, SiiRut};
use crate::error::DteError;
use crate::models::{SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload, SiiDtePayload};
use crate::xml::{SII_NAMESPACE, XmlDocument, sign, verify};

/// Assembles, signs and stores the XML of a pending or claimed envelope, which ends `signed`.
///
/// Everything runs in one transaction: a failure leaves no payload and the envelope as it was.
///
/// # Errors
///
/// Returns [`DteError::Envelope`] for an envelope that is not pending, is empty, is over the limit
/// or mixes documents that do not belong together, and the failures of signing.
pub async fn assemble(envelope: &mut SiiDteEnvelope) -> laravel::Result<()> {
    crate::boxed(async move {
        let result = db::transaction(async |_| {
            let id = envelope.id;

            if envelope.status == EnvelopeStatus::Pending {
                let claimed = update!(
                    SiiDteEnvelope::query().filter(
                        SiiDteEnvelope::id.eq(id)
                            & SiiDteEnvelope::where_status(EnvelopeStatus::Pending)
                    ) {
                        status: EnvelopeStatus::Assembling,
                    }
                )
                .await?;

                if claimed < 1 {
                    return Err(not_pending());
                }
            } else if envelope.status != EnvelopeStatus::Assembling {
                return Err(not_pending());
            }

            let mut stored = SiiDteEnvelope::query()
                .use_write_connection()
                .find_or_fail(id)
                .await?;
            let documents = documents(&stored, None).await?;

            stored.transition_to(EnvelopeStatus::Signing).await?;

            let xml = build(&stored, &documents, None).await?;
            let existing = SiiDteEnvelopePayload::query()
                .use_write_connection()
                .filter(SiiDteEnvelopePayload::sii_dte_envelope_id.eq(id))
                .first()
                .await?;

            match existing {
                Some(mut payload) => {
                    update!(payload { xml }).await?;
                }
                None => {
                    create!(SiiDteEnvelopePayload {
                        sii_dte_envelope_id: id,
                        xml,
                    })
                    .await?;
                }
            }

            stored.transition_to(EnvelopeStatus::Signed).await?;

            Ok(stored)
        })
        .await;

        match result {
            Ok(stored) => {
                *envelope = stored;
                Ok(())
            }
            Err(error) => {
                tracing::error!(
                    flow = "envelope-build",
                    envelope_id = envelope.id,
                    %error,
                    "Envelope assembly failed, rolling back the envelope build."
                );
                Err(error)
            }
        }
    })
    .await
}

/// Builds the signed XML of the documents of `envelope` that go to `receiver`, storing nothing:
/// the file that is mailed to a receiver. It also takes documents already sent or accepted, and
/// leaves out rejected and annulled ones.
///
/// # Errors
///
/// Those of [`assemble`], except the status checks.
pub async fn assemble_for_sharing(
    envelope: &SiiDteEnvelope,
    receiver: &Rut,
) -> laravel::Result<String> {
    crate::boxed(async move {
        let documents = documents(envelope, Some(receiver)).await?;

        build(envelope, &documents, Some(receiver)).await
    })
    .await
}

/// The error of a duplicate run.
fn not_pending() -> laravel::Error {
    DteError::Envelope("Only pending DTE envelopes may be assembled.".to_owned()).into()
}

/// Reads and validates the documents of an envelope, in the order they are embedded.
async fn documents(
    envelope: &SiiDteEnvelope,
    receiver: Option<&Rut>,
) -> laravel::Result<Vec<SiiDte>> {
    let mut documents: Vec<SiiDte> = SiiDte::query()
        .use_write_connection()
        .filter(SiiDte::sii_dte_envelope_id.eq(envelope.id))
        .get()
        .await?
        .into_iter()
        .filter(|dte: &SiiDte| {
            receiver.is_none_or(|rut| {
                dte.receiver.num == rut.num
                    && !matches!(dte.status, DteStatus::Rejected | DteStatus::Annulled)
            })
        })
        .collect();

    if documents.is_empty() {
        return Err(DteError::Envelope(
            "The DTE envelope must contain at least one signed document.".to_owned(),
        )
        .into());
    }

    let config = laravel::config();
    let limits = &config.section::<DteConfig>().envelopes.max;
    let maximum = if envelope.is_receipt() {
        limits.receipts
    } else {
        limits.documents
    };

    if maximum < 1 {
        return Err(DteError::Envelope(
            "The envelope document limit must be a positive integer.".to_owned(),
        )
        .into());
    }
    if documents.len() > maximum as usize {
        return Err(DteError::Envelope(
            "The DTE envelope exceeds the configured document limit.".to_owned(),
        )
        .into());
    }

    // A shared envelope is mailed after SII got it, when its documents have moved on.
    let ready = |status| {
        DteStatus::compiled_values().contains(&status)
            || (receiver.is_some() && matches!(status, DteStatus::Sent | DteStatus::Accepted))
    };
    let invalid = documents.iter().any(|dte| {
        dte.issuer != envelope.issuer
            || !ready(dte.status)
            || dte
                .dte_type()
                .map_or(true, |kind| kind.is_receipt() != envelope.is_receipt())
    });

    if invalid {
        return Err(DteError::Envelope(
            "The DTE envelope documents must share its issuer, compiled state, and receipt type."
                .to_owned(),
        )
        .into());
    }

    // `metadata.sort_order` first (documents without one before), then the key.
    documents.sort_by_key(|dte| {
        let order = dte
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.0.get("sort_order"))
            .and_then(Value::as_i64);

        (order, dte.id)
    });

    Ok(documents)
}

/// Writes the envelope around the signed documents and signs `SetDTE`.
async fn build(
    envelope: &SiiDteEnvelope,
    documents: &[SiiDte],
    receiver: Option<&Rut>,
) -> laravel::Result<String> {
    let tag = if envelope.is_receipt() {
        "EnvioBOLETA"
    } else {
        "EnvioDTE"
    };
    let now = laravel::now().timestamp().in_tz("America/Santiago")?;
    let receiver = receiver.map_or_else(|| SiiRut::Sii.to_rut(), Clone::clone);
    let mut counts = BTreeMap::new();

    for dte in documents {
        *counts.entry(dte.document_type).or_insert(0_usize) += 1;
    }

    // The layout is PHP's `XMLWriter` output, line breaks included.
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n\
         <{tag} xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns=\"{SII_NAMESPACE}\" \
         xsi:schemaLocation=\"{SII_NAMESPACE} EnvioDTE_v10.xsd\" version=\"1.0\">\n\
         <SetDTE ID=\"SetDoc\">\n\
         <Caratula version=\"1.0\"><RutEmisor>{issuer}</RutEmisor>\n\
         <RutEnvia>{sender}</RutEnvia>\n\
         <RutReceptor>{receiver}</RutReceptor>\n\
         <FchResol>{date}</FchResol>\n\
         <NroResol>{number}</NroResol>\n\
         <TmstFirmaEnv>{stamp}</TmstFirmaEnv>\n",
        issuer = envelope.issuer.format_basic(),
        sender = envelope.sender.format_basic(),
        receiver = receiver.format_basic(),
        date = envelope.resolution_date,
        number = envelope.resolution_number,
        stamp = format_sii_timestamp(now.datetime()),
    );

    for (kind, total) in &counts {
        // Writing to a `String` can't fail.
        let _ = write!(
            xml,
            "\n<SubTotDTE><TpoDTE>{kind}</TpoDTE><NroDTE>{total}</NroDTE></SubTotDTE>"
        );
    }
    xml.push_str("\n</Caratula>\n");

    let issuer_certificate = if envelope.is_receipt() {
        Some(certificate(&envelope.issuer).await?)
    } else {
        None
    };

    for dte in documents {
        xml.push_str(&embedded(dte, issuer_certificate.as_ref()).await?);
    }
    let _ = write!(xml, "\n</SetDTE>\n</{tag}>\n");

    let mut document = XmlDocument::parse(&xml)?;

    sign(
        &mut document,
        "SetDoc",
        &certificate(&envelope.sender).await?,
    )?;
    verify(&document, Some("SetDoc")).map_err(DteError::from)?;

    Ok(document.to_xml())
}

/// The certificate of `rut`.
async fn certificate(rut: &Rut) -> laravel::Result<DigitalCertificate> {
    laravel::resolve::<dyn CertificateResolver>()
        .await?
        .certificate(rut.clone())
        .await?
        .ok_or_else(|| {
            DteError::Certificate(
                "No digital certificate is available for the envelope sender.".to_owned(),
            )
            .into()
        })
}

/// The `DTE` element of a document, as it goes into the envelope.
///
/// A receipt is rewritten to the boleta schema and signed again with `issuer_certificate`.
async fn embedded(
    dte: &SiiDte,
    issuer_certificate: Option<&DigitalCertificate>,
) -> laravel::Result<String> {
    let xml = SiiDtePayload::query()
        .use_write_connection()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first()
        .await?
        .and_then(|payload| payload.xml)
        .ok_or_else(|| {
            DteError::Envelope(
                "Every envelope document must contain a signed XML payload.".to_owned(),
            )
        })?;
    let document = match issuer_certificate {
        Some(certificate) => {
            let id = format!("F{}T{}", dte.folio.unwrap_or_default(), dte.document_type);

            receipt::to_boleta_schema(&xml, &id, certificate)?
        }
        _ => XmlDocument::parse(&xml)?,
    };
    let root = document.root_element()?;

    if document.name(root) != Some("DTE") {
        return Err(DteError::Envelope(
            "An envelope payload does not contain a DTE root element.".to_owned(),
        )
        .into());
    }

    Ok(document.node_to_xml(root))
}
