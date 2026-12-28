//! Turns a pending document into stamped and signed XML.

use laravel::model::update;

use crate::caf::{self, CafData};
use crate::casts::PayloadBlocks;
use crate::config::DteConfig;
use crate::contracts::CertificateResolver;
use crate::encoding::format_sii_timestamp;
use crate::enums::{DteStatus, DteType};
use crate::error::DteError;
use crate::events::{DteBuilding, DteBuilt, DteCompiled, DteCompiling};
use crate::models::{SiiCaf, SiiDte, SiiDtePayload};
use crate::xml::{XmlDocument, XmlWriter, XsdValidator, sign, sign_timbre, verify};

/// Longest name the stamp carries.
const STAMP_NAME_CHARACTERS: usize = 40;

/// Gives the document a folio, writes its XML, stamps it, signs it and leaves it in the outbox.
///
/// The `dte:compile` command and the [`CompileDte`](crate::jobs::CompileDte) job call this. Without
/// folios it comes back as `requires_caf`. A failure after the claim returns the document to draft
/// with the stage and message; see [`SiiDte::fail_to_draft`].
///
/// # Errors
///
/// Returns [`DteError::AlreadyProcessing`] when another process claimed it or it is building,
/// [`DteError::NotCompilable`] for a status that does not compile, and the failures of the steps.
pub async fn compile(dte: SiiDte) -> laravel::Result<SiiDte> {
    crate::boxed(async move {
        let id = dte.id;

        let mut claimed = false;

        match Box::pin(run(dte, &mut claimed)).await {
            Ok(dte) => Ok(dte),
            // A run that never won the claim must not touch the winner's work.
            Err(error) if !claimed => Err(error),
            Err(error) => {
                let stored = super::fresh(id).await?;

                // A document that left these states meanwhile is not this run's to undo.
                if matches!(stored.status, DteStatus::Building | DteStatus::Signing) {
                    let kind = error
                        .downcast_ref::<DteError>()
                        .map(|error| variant_name(&format!("{error:?}")));

                    stored
                        .fail_to_draft("compile", kind.as_deref(), &error.to_string())
                        .await?;
                }

                Err(error)
            }
        }
    })
    .await
}

/// The name of an error variant out of its `Debug` text.
fn variant_name(debug: &str) -> String {
    debug
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The steps of [`compile`], in order.
async fn run(mut dte: SiiDte, claimed: &mut bool) -> laravel::Result<SiiDte> {
    DteCompiling { dte: dte.clone() }.dispatch().await?;

    Box::pin(claim(&mut dte)).await?;
    *claimed = true;

    if dte.folio.is_none() || dte.sii_caf_id.is_none() {
        match Box::pin(allocate_folio(&dte)).await {
            Ok(()) => dte = super::fresh(dte.id).await?,
            Err(error) if is_depleted(&error) => {
                dte.transition_to(DteStatus::RequiresCaf).await?;

                return Ok(dte);
            }
            Err(error) => return Err(error),
        }
    }

    DteBuilding { dte: dte.clone() }.dispatch().await?;

    let mut payload = SiiDtePayload::query()
        .use_write_connection()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first()
        .await?
        .ok_or(DteError::MissingPayload)?;
    let blocks = payload.blocks();
    let folio = dte.folio.ok_or(DteError::NotCompilable)?;
    let iva_rate = laravel::config().section::<DteConfig>().iva_rate()?;
    let mut writer = XmlWriter::new();
    let element_id = format!("F{folio}T{}", dte.document_type);

    writer
        .declaration()
        .start("DTE")
        .attribute("version", "1.0")
        .start("Documento")
        .attribute("ID", &element_id);
    blocks.to_xml(&mut writer, folio, iva_rate);
    writer.element("TmstFirma", &santiago_timestamp()?);

    DteBuilt { dte: dte.clone() }.dispatch().await?;

    // PHP puts every element on its own line. Text is escaped, so `><` only joins two tags.
    let body = writer.finish().replace("><", ">\n<");
    let stamp = Box::pin(stamp(&dte, &blocks)).await?;
    let body = body.replacen("\n<TmstFirma>", &format!("\n{stamp}<TmstFirma>"), 1);
    // `finish` closed `Documento` and `DTE`; the signature goes between them.
    let mut document = XmlDocument::parse(&body)?;

    let certificate = laravel::resolve::<dyn CertificateResolver>()
        .await?
        .certificate(dte.issuer.clone())
        .await?
        .ok_or_else(|| {
            DteError::Certificate(
                "No digital certificate is available for the DTE issuer.".to_owned(),
            )
        })?;

    dte.transition_to(DteStatus::Signing).await?;
    sign(&mut document, &element_id, &certificate)?;
    verify(&document, Some(&element_id)).map_err(DteError::from)?;

    let xml = document.to_xml();
    // Checked before the outbox: PHP checks afterwards and leaves an invalid document packable.
    Box::pin(validate_schema(&dte, &xml)).await?;

    update!(payload { xml: Some(xml) }).await?;
    dte.transition_to(DteStatus::Outbox).await?;

    DteCompiled { dte: dte.clone() }.dispatch().await?;

    Ok(dte)
}

/// Takes a pending document for this process. A building one belongs to another run; if that run
/// crashed, [`reclaim_stale`](crate::envelopes::reclaim_stale) returns it to draft.
async fn claim(dte: &mut SiiDte) -> laravel::Result<()> {
    if dte.status.is_not_compilable() {
        return Err(DteError::NotCompilable.into());
    }

    let claimed = update!(
        SiiDte::query()
            .filter(SiiDte::id.eq(dte.id) & SiiDte::where_status(DteStatus::Pending))
        {
            status: DteStatus::Building,
            failure: None,
        }
    )
    .await?;

    if claimed < 1 {
        return Err(DteError::AlreadyProcessing.into());
    }

    *dte = super::fresh(dte.id).await?;

    Ok(())
}

/// Allocates a folio and writes it on the document in the same transaction.
async fn allocate_folio(dte: &SiiDte) -> laravel::Result<()> {
    let id = dte.id;

    caf::allocate(
        &dte.issuer,
        dte.dte_type()?,
        async move |caf: &SiiCaf, folio: u32| {
            let assigned = update!(
                SiiDte::query().filter(
                    SiiDte::id.eq(id) & (SiiDte::folio.is_null() | SiiDte::sii_caf_id.is_null())
                ) {
                    sii_caf_id: Some(caf.id),
                    folio: Some(folio),
                }
            )
            .await?;

            // The error rolls the folio back to the CAF.
            if assigned < 1 {
                return Err(DteError::AlreadyProcessing.into());
            }

            Ok(())
        },
    )
    .await
}

/// Whether the error says no folio is left.
fn is_depleted(error: &laravel::Error) -> bool {
    matches!(
        error.downcast_ref::<DteError>(),
        Some(DteError::CafDepleted(_))
    )
}

/// Now in Santiago, as SII writes moments.
fn santiago_timestamp() -> laravel::Result<String> {
    let local = laravel::now().timestamp().in_tz("America/Santiago")?;

    Ok(format_sii_timestamp(local.datetime()))
}

/// Writes the electronic stamp (`TED`): its data, the folio authorization and their signature.
async fn stamp(dte: &SiiDte, blocks: &PayloadBlocks) -> laravel::Result<String> {
    let caf = SiiCaf::query()
        .use_write_connection()
        .find_or_fail(dte.sii_caf_id.ok_or(DteError::NotCompilable)?)
        .await?;
    let authorization = XmlDocument::parse(&caf.xml.0)?;
    let node = *authorization.find_by_name("CAF").first().ok_or_else(|| {
        DteError::InvalidCaf("The allocated CAF XML does not contain a CAF element.".to_owned())
    })?;
    let cut = |text: &str| text.chars().take(STAMP_NAME_CHARACTERS).collect::<String>();
    let issued_on = blocks
        .header_id_doc
        .as_ref()
        .map(|id_doc| id_doc.issued_on.as_str())
        .unwrap_or_default();
    let receiver = blocks
        .header_receiver
        .as_ref()
        .map(|receiver| cut(&receiver.name))
        .unwrap_or_default();
    let mut details = XmlWriter::new();

    // PHP drops `&` from the names; SII's manual asks for `&amp;`, which the writer produces.
    details
        .start("DD")
        .element("RE", &dte.issuer.format_basic())
        .element("TD", &dte.document_type.to_string())
        .element("F", &dte.folio.unwrap_or_default().to_string())
        .element("FE", issued_on)
        .element("RR", &dte.receiver.format_basic())
        .element("RSR", &receiver)
        .element("MNT", &dte.amount_total.to_string());

    if let Some(item) = blocks
        .detail_items
        .items
        .first()
        .filter(|i| !i.name.is_empty())
    {
        details.element("IT1", &cut(&item.name));
    }

    details
        .raw(&authorization.node_to_xml(node))
        .element("TSTED", &santiago_timestamp()?);

    let details = details.finish();
    let parsed = XmlDocument::parse(&details)?;
    let key = CafData::parse(&caf.xml.0)?.private_key;
    let signature = sign_timbre(&parsed, parsed.root_element()?, &key)?;

    Ok(format!(
        "<TED version=\"1.0\">{details}<FRMT algoritmo=\"SHA1withRSA\">{signature}</FRMT></TED>"
    ))
}

/// Validates against the SII schema when enabled.
async fn validate_schema(dte: &SiiDte, xml: &str) -> laravel::Result<()> {
    if !laravel::config()
        .section::<DteConfig>()
        .validation
        .xsd_enabled
    {
        return Ok(());
    }

    let kind = dte.dte_type()?;

    // `DTE_v10.xsd` does not list receipts and liquidations, so it would refuse all of them.
    if kind.is_receipt() || kind == DteType::InvoiceLiquidation {
        return Ok(());
    }

    let Some(schema) = kind.schema_xsd() else {
        return Ok(());
    };
    // The document has no namespace, as SII's samples; the schema asks for one.
    let namespaced = xml.replacen(
        "<DTE version=\"1.0\">",
        "<DTE xmlns=\"http://www.sii.cl/SiiDte\" version=\"1.0\">",
        1,
    );

    laravel::resolve::<XsdValidator>()
        .await?
        .validate(&XmlDocument::parse(&namespaced)?, schema)?;

    Ok(())
}
