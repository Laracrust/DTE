//! Rewrites a compiled receipt into the form `EnvioBOLETA_v11.xsd` accepts.
//!
//! PHP writes receipts with the element names of an invoice, which that schema refuses. Only the
//! uploaded copy changes; the stored document and its stamp (`TED`) stay as compiled.

use crate::certificate::DigitalCertificate;
use crate::error::DteError;
use crate::xml::{XmlDocument, sign};

/// Service indicator of an ordinary sale of goods and services.
const SALE_OF_GOODS_AND_SERVICES: &str = "3";

/// Applies the boleta names to `xml` and signs the element `id` again.
///
/// # Errors
///
/// Returns [`DteError::InvalidXml`] for a document without its signature or date, and the failures
/// of signing.
pub(super) fn to_boleta_schema(
    xml: &str,
    id: &str,
    certificate: &DigitalCertificate,
) -> Result<XmlDocument, DteError> {
    let incomplete = || DteError::InvalidXml("the receipt is incomplete".to_owned());
    let start = xml.find("<Signature ").ok_or_else(incomplete)?;
    let end = xml.find("</Signature>").ok_or_else(incomplete)? + "</Signature>".len();
    // Escaped text holds no `<`, so these replacements only ever match tags.
    let mut body = [&xml[..start], &xml[end..]].concat().replacen(
        "</FchEmis>\n",
        &format!("</FchEmis>\n<IndServicio>{SALE_OF_GOODS_AND_SERVICES}</IndServicio>\n"),
        1,
    );

    for (old, new) in [("RznSoc", "RznSocEmisor"), ("GiroEmis", "GiroEmisor")] {
        body = body
            .replace(&format!("<{old}>"), &format!("<{new}>"))
            .replace(&format!("</{old}>"), &format!("</{new}>"));
    }
    for name in ["Telefono", "Acteco", "GiroRecep", "TasaIVA"] {
        remove_elements(&mut body, name);
    }

    let mut document = XmlDocument::parse(&body)?;
    sign(&mut document, id, certificate)?;

    Ok(document)
}

/// Removes every `<name>text</name>` line.
fn remove_elements(xml: &mut String, name: &str) {
    let (open, close) = (format!("<{name}>"), format!("</{name}>\n"));

    while let Some(start) = xml.find(&open)
        && let Some(length) = xml[start..].find(&close)
    {
        xml.replace_range(start..start + length + close.len(), "");
    }
}
