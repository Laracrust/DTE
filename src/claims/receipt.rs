//! The signed receipt of goods or services of Ley 19.983 (`EnvioRecibos`).

use laracrust_rut::Rut;
use laravel::time::civil::DateTime;

use crate::certificate::DigitalCertificate;
use crate::encoding::format_sii_timestamp;
use crate::enums::DteType;
use crate::error::DteError;
use crate::models::SiiInboundDocument;
use crate::xml::{SII_NAMESPACE, XmlDocument, XmlWriter, sign};

/// The legal text every receipt declares.
const DECLARATION: &str = "El acuse de recibo que se declara en este acto, de acuerdo a lo \
dispuesto en la letra b) del Art. 4, y la letra c) del Art. 5 de la Ley 19.983, acredita que la \
entrega de mercaderias o servicio(s) prestado(s) ha(n) sido recibido(s).";

/// Writes and signs commercial receipts.
pub struct CommercialReceiptBuilder;

impl CommercialReceiptBuilder {
    /// Returns the receipt of `document`, signed by `signer` at `location`. `signed_at` defaults
    /// to now in Chile.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::Claim`] for a kind of document without receipt, and the failures of
    /// signing.
    pub fn build(
        document: &SiiInboundDocument,
        signer: &Rut,
        location: &str,
        certificate: &DigitalCertificate,
        signed_at: Option<DateTime>,
    ) -> laravel::Result<String> {
        let kind = DteType::from_code(document.document_type.into())
            .ok_or(DteError::UnknownDocumentType(document.document_type))?;

        if !matches!(
            kind,
            DteType::Invoice
                | DteType::InvoiceExempt
                | DteType::InvoiceLiquidation
                | DteType::PurchaseInvoice
                | DteType::DispatchGuide
        ) {
            return Err(DteError::Claim(
                "The DTE type does not support a Ley 19.983 commercial receipt.".to_owned(),
            )
            .into());
        }

        let signed_at = match signed_at {
            Some(moment) => moment,
            None => laravel::now()
                .timestamp()
                .in_tz("America/Santiago")?
                .datetime(),
        };
        let stamp = format_sii_timestamp(signed_at);
        let folio = document.folio.to_string();
        let set_id = format!("SetRecibos-{folio}");
        let receipt_id = format!("Recibo-{}-{folio}", document.document_type);
        let mut writer = XmlWriter::new();

        writer
            .declaration()
            .start("EnvioRecibos")
            .attribute("version", "1.0")
            .attribute("xmlns", SII_NAMESPACE)
            .start("SetRecibos")
            .attribute("ID", &set_id)
            .start("Caratula")
            .attribute("version", "1.0")
            .element("RutResponde", &document.receiver.format_basic())
            .element("RutRecibe", &document.issuer.format_basic())
            .element("TmstFirmaEnv", &stamp)
            .end()
            .start("Recibo")
            .attribute("version", "1.0")
            .start("DocumentoRecibo")
            .attribute("ID", &receipt_id)
            .element("TipoDoc", &document.document_type.to_string())
            .element("Folio", &folio)
            .element("FchEmis", &document.issued_on.to_string())
            .element("RUTEmisor", &document.issuer.format_basic())
            .element("RUTRecep", &document.receiver.format_basic())
            .element("MntTotal", &document.amount_total.to_string())
            .element("Recinto", location)
            .element("RutFirma", &signer.format_basic())
            .element("Declaracion", DECLARATION)
            .element("TmstFirmaRecibo", &stamp);

        let mut xml = XmlDocument::parse(&writer.finish())?;
        // The receipt first: the set is signed over it.
        sign(&mut xml, &receipt_id, certificate)?;
        sign(&mut xml, &set_id, certificate)?;

        Ok(xml.to_xml())
    }
}
