//! `EnvioDTE`: documents a supplier sends.

use std::any::Any;
use std::sync::Arc;

use laracrust_rut::Rut;
use laravel::model::{create, update};
use laravel::time::civil::Date;

use super::{DteAuthenticityVerifier, child, refused, signed, tenant, text};
use crate::enums::{DteType, InboundDteStatus};
use crate::error::DteError;
use crate::events::{InboundDteReceived, InboundForgedDteReceived};
use crate::models::{SiiInboundDocument, SiiInboundDocumentPayload};
use crate::xml::{NodeId, SIGNATURE_NAMESPACE, Verifier};

/// Most documents SII allows in one envelope.
const MAX_DOCUMENTS: usize = 2000;

/// What the signed elements of an envelope say.
pub(super) struct Envelope {
    pub(super) receiver: Rut,
    documents: Vec<Received>,
}

/// One document of an envelope.
struct Received {
    issuer: Rut,
    kind: DteType,
    folio: u32,
    issued_on: Date,
    amount_total: i64,
    xml: String,
}

/// An envelope after SII was asked about its documents.
pub(super) struct Checked {
    pub(super) receiver: Rut,
    tenant: Arc<dyn Any + Send + Sync>,
    documents: Vec<(Received, bool)>,
}

/// Verifies the envelope and every document signature and reads their headers.
pub(super) fn read(verifier: &Verifier<'_>, root: NodeId) -> Result<Envelope, DteError> {
    let xml = verifier.document;
    let set = signed(verifier, child(xml, root, "SetDTE")?)?;
    let receiver = rut(&text(xml, set, &["Caratula", "RutReceptor"])?)?;
    let dtes = xml.children_named(set, "DTE");

    if dtes.len() > MAX_DOCUMENTS {
        return Err(refused("too many documents"));
    }

    let documents = dtes
        .into_iter()
        .map(|dte| read_document(verifier, dte))
        .collect::<Result<_, _>>()?;

    Ok(Envelope {
        receiver,
        documents,
    })
}

fn read_document(verifier: &Verifier<'_>, dte: NodeId) -> Result<Received, DteError> {
    let xml = verifier.document;
    // Anything else would be stored and offered as part of the document without being signed.
    let body = match xml.child_elements(dte).as_slice() {
        &[body, signature]
            if matches!(
                xml.name(body),
                Some("Documento" | "Liquidacion" | "Exportaciones")
            ) && xml.name(signature) == Some("Signature")
                && xml.namespace(signature) == Some(SIGNATURE_NAMESPACE) =>
        {
            body
        }
        _ => return Err(refused("a DTE is not one document and its signature")),
    };
    let header = child(xml, signed(verifier, body)?, "Encabezado")?;
    let code = number::<u8>(&text(xml, header, &["IdDoc", "TipoDTE"])?)?;

    Ok(Received {
        issuer: rut(&text(xml, header, &["Emisor", "RUTEmisor"])?)?,
        kind: DteType::from_code(code.into()).ok_or(DteError::UnknownDocumentType(code))?,
        folio: number(&text(xml, header, &["IdDoc", "Folio"])?)?,
        issued_on: text(xml, header, &["IdDoc", "FchEmis"])?
            .parse()
            .map_err(|_| refused("unreadable issue date"))?,
        amount_total: number::<u32>(&text(xml, header, &["Totales", "MntTotal"])?)?.into(),
        xml: xml.node_to_xml(dte),
    })
}

fn rut(text: &str) -> Result<Rut, DteError> {
    Rut::parse(text).map_err(|_| refused("unreadable RUT"))
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, DteError> {
    text.parse().map_err(|_| refused("unreadable number"))
}

/// Finds the tenant and asks SII about each document, before anything is written.
pub(super) async fn check(envelope: Envelope) -> laravel::Result<Checked> {
    let tenant = tenant(&envelope.receiver).await?;
    let mut documents = Vec::new();

    for document in envelope.documents {
        let authentic = DteAuthenticityVerifier
            .verify(
                &document.issuer,
                &envelope.receiver,
                document.kind,
                document.folio,
                document.issued_on,
                document.amount_total,
            )
            .await?;

        documents.push((document, authentic));
    }

    Ok(Checked {
        receiver: envelope.receiver,
        tenant,
        documents,
    })
}

/// Stores the documents, adopting the phantom the RCV may have created.
///
/// A row that already holds a genuine or answered document is never touched again, so a later
/// email cannot replace or reopen it.
pub(super) async fn store(
    checked: &Checked,
    log_id: i64,
) -> laravel::Result<Vec<SiiInboundDocument>> {
    let mut stored = Vec::new();

    for (received, authentic) in &checked.documents {
        let status = if *authentic {
            InboundDteStatus::Received
        } else {
            InboundDteStatus::Forged
        };
        let existing = SiiInboundDocument::query()
            .use_write_connection()
            .filter(
                SiiInboundDocument::issuer.eq(&received.issuer)
                    & SiiInboundDocument::receiver.eq(&checked.receiver)
                    & SiiInboundDocument::where_document_type(received.kind)
                    & SiiInboundDocument::folio.eq(received.folio),
            )
            .first()
            .await?;
        let now = laravel::now().timestamp();
        let document = match existing {
            None => {
                create!(SiiInboundDocument {
                    sii_interchange_log_id: Some(log_id),
                    issuer: received.issuer.clone(),
                    receiver: checked.receiver.clone(),
                    document_type: received.kind.code() as u8,
                    folio: received.folio,
                    issued_on: received.issued_on,
                    amount_total: received.amount_total,
                    status,
                    received_at: Some(now),
                    validated_at: Some(now),
                })
                .await?
            }
            Some(mut document) => {
                let replaceable = match document.status {
                    InboundDteStatus::Forged => true,
                    InboundDteStatus::PhantomPending => *authentic,
                    _ => false,
                };

                if !replaceable {
                    tracing::warn!(
                        document_id = document.id,
                        authentic,
                        "Ignored another copy of a stored document."
                    );
                    continue;
                }

                update!(document {
                    sii_interchange_log_id: Some(log_id),
                    issued_on: received.issued_on,
                    amount_total: received.amount_total,
                    status,
                    validated_at: Some(now),
                })
                .await?;

                document
            }
        };

        match SiiInboundDocumentPayload::query()
            .use_write_connection()
            .filter(SiiInboundDocumentPayload::sii_inbound_document_id.eq(document.id))
            .first()
            .await?
        {
            Some(mut payload) => {
                update!(payload {
                    xml: Some(received.xml.clone())
                })
                .await?;
            }
            None => {
                create!(SiiInboundDocumentPayload {
                    sii_inbound_document_id: document.id,
                    xml: Some(received.xml.clone()),
                })
                .await?;
            }
        }

        if *authentic {
            InboundDteReceived {
                document: document.clone(),
                tenant: checked.tenant.clone(),
            }
            .dispatch()
            .await?;
        } else {
            InboundForgedDteReceived {
                document: document.clone(),
                tenant: checked.tenant.clone(),
            }
            .dispatch()
            .await?;
        }

        stored.push(document);
    }

    Ok(stored)
}
