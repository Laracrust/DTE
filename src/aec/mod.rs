//! Electronic cession files (AEC) that transfer invoices to a factoring company.
//!
//! [`SiiDte::cede`] records a cession; [`compile`] writes and signs the AEC file.

mod builder;

use laravel::time::civil::DateTime;

pub use builder::AecCessionBuilder;

use crate::certificate::DigitalCertificate;
use crate::data::CessionData;
use crate::encoding::format_sii_timestamp;
use crate::enums::DteType;
use crate::error::DteError;
use crate::models::{SiiDte, SiiDtePayload};
use crate::xml::{XmlDocument, XmlWriter, sign};
use laracrust_rut::Rut;

/// Everything an AEC states besides the invoice it cedes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AecData {
    /// The assignee and the terms.
    pub cession: CessionData,
    /// XML holding the `Recibo` of the merchandise.
    pub receipt_xml: String,
    /// RUT of the person who signs the cession.
    pub authorized_signer: Rut,
    /// Name of that person.
    pub authorized_name: String,
    /// Email of the assignor.
    pub cedent_email: String,
    /// Moment of the cession, in Santiago time; `None` for now.
    pub signed_at: Option<DateTime>,
}

/// Builds the signed AEC that cedes `dte`, as text whose declaration says ISO-8859-1.
///
/// The file is not stored nor uploaded.
///
/// # Errors
///
/// Returns [`DteError::InvalidInput`] for a type that can't be ceded or a document without folio,
/// date or signed XML, [`DteError::InvalidXml`] when a source XML lacks its `DTE` or `Recibo`, and
/// [`DteError::Certificate`] when the key can't sign.
pub async fn compile(
    dte: &SiiDte,
    data: &AecData,
    certificate: &DigitalCertificate,
) -> laravel::Result<String> {
    transferable(dte)?;

    let payload = SiiDtePayload::query()
        .use_write_connection()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first()
        .await?;
    let not_compiled = || {
        DteError::InvalidInput(
            "The AEC requires a compiled DTE with a folio and signed XML payload.".to_owned(),
        )
    };
    let payload = payload.ok_or_else(not_compiled)?;
    let (Some(folio), Some(issued_on), Some(dte_xml)) =
        (dte.folio, dte.issued_on, payload.xml.as_deref())
    else {
        return Err(not_compiled().into());
    };

    let signed_at = match data.signed_at {
        Some(moment) => moment,
        None => laravel::now()
            .timestamp()
            .in_tz("America/Santiago")?
            .datetime(),
    };
    let moment = format_sii_timestamp(signed_at);
    let blocks = payload.blocks();
    let (cedent_name, cedent_address) = blocks
        .header_issuer
        .as_ref()
        .map(|issuer| (issuer.name.as_str(), issuer.address.as_str()))
        .unwrap_or_default();
    let debtor_email = blocks
        .header_receiver
        .as_ref()
        .and_then(|receiver| receiver.email.as_deref())
        .filter(|email| !email.is_empty());

    let kind = dte.document_type;
    let aec_id = format!("AEC-{kind}-{folio}");
    let ceded_id = format!("DTECedido-{kind}-{folio}");
    let cession_id = format!("Cesion-1-{folio}");
    let issuer = dte.issuer.format_basic();
    let cession = &data.cession;
    let mut writer = XmlWriter::new();

    writer
        .declaration()
        .start("AEC")
        .attribute("xmlns", "http://www.sii.cl/SiiDte")
        .attribute("version", "1.0")
        .start("DocumentoAEC")
        .attribute("ID", &aec_id)
        .start("Caratula")
        .attribute("version", "1.0")
        .element("RutCedente", &issuer)
        .element("RutCesionario", &cession.assignee_rut.format_basic())
        .element("TmstFirmaEnvio", &moment)
        .end()
        .start("Cesiones")
        .start("DTECedido")
        .attribute("version", "1.0")
        .start("DocumentoDTECedido")
        .attribute("ID", &ceded_id)
        .raw(&source_element(dte_xml, "DTE")?)
        .raw(&source_element(&data.receipt_xml, "Recibo")?)
        .element("TmstFirma", &moment)
        .end()
        .end()
        .start("Cesion")
        .attribute("version", "1.0")
        .start("DocumentoCesion")
        .attribute("ID", &cession_id)
        .element("SeqCesion", "1")
        .start("IdDTE")
        .element("TipoDTE", &kind.to_string())
        .element("RUTEmisor", &issuer)
        .element("RUTReceptor", &dte.receiver.format_basic())
        .element("Folio", &folio.to_string())
        .element("FchEmis", &issued_on.to_string())
        .element("MntTotal", &dte.amount_total.to_string())
        .end()
        .start("Cedente")
        .element("RUT", &issuer)
        .element("RazonSocial", cedent_name)
        .element("Direccion", cedent_address)
        .element("eMail", &data.cedent_email)
        .start("RUTAutorizado")
        .element("RUT", &data.authorized_signer.format_basic())
        .element("Nombre", &data.authorized_name)
        .end()
        .end()
        .start("Cesionario")
        .element("RUT", &cession.assignee_rut.format_basic())
        .element("RazonSocial", &cession.assignee_name)
        .element("Direccion", &cession.assignee_address)
        .element("eMail", &cession.assignee_email)
        .end()
        .element("MontoCesion", &cession.amount.to_string())
        .element("UltimoVencimiento", &cession.last_due_date.to_string());

    if let Some(terms) = &cession.terms {
        writer.element("OtrasCondiciones", terms);
    }
    if let Some(email) = debtor_email {
        writer.element("eMailDeudor", email);
    }

    writer.element("TmstCesion", &moment);

    let mut document = XmlDocument::parse(&writer.finish())?;

    // The outer signature covers the two inner ones, so it goes last.
    for id in [&ceded_id, &cession_id, &aec_id] {
        sign(&mut document, id, certificate)?;
    }

    Ok(document.to_xml())
}

/// Refuses a kind of document that SII does not let be ceded.
fn transferable(dte: &SiiDte) -> Result<(), DteError> {
    if DteType::AEC_TRANSFERABLE
        .iter()
        .any(|kind| kind.code() == u32::from(dte.document_type))
    {
        return Ok(());
    }

    Err(DteError::InvalidInput(
        "The DTE type cannot be transferred through an AEC.".to_owned(),
    ))
}

/// The first element named `name` of `xml`, as XML text without its inherited namespaces.
fn source_element(xml: &str, name: &str) -> Result<String, DteError> {
    let document = XmlDocument::parse(xml)?;
    let node = *document.find_by_name(name).first().ok_or_else(|| {
        DteError::InvalidXml(format!(
            "The XML payload does not contain a [{name}] element."
        ))
    })?;

    Ok(document.node_to_xml(node))
}
