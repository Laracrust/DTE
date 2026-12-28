//! The XML signatures SII reads: RSA with SHA-1, placed beside the element they cover.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha1::{Digest, Sha1};

use super::document::{NodeId, XmlDocument};
use super::writer::escape_attribute;
use crate::certificate::DigitalCertificate;
use crate::error::DteError;

/// Columns of the wrapped `SignatureValue`, as RFC 2045 and SII ask.
const SIGNATURE_COLUMNS: usize = 76;

/// Signs the element whose `ID` is `id`, appending the `Signature` to its parent.
///
/// The signature is canonicalized in its final place, so it covers the namespaces it inherits
/// there.
///
/// # Errors
///
/// Returns [`DteError::InvalidXml`] when no element, or more than one, has the ID, and
/// [`DteError::Certificate`] when the key cannot sign.
pub fn sign(
    document: &mut XmlDocument,
    id: &str,
    certificate: &DigitalCertificate,
) -> Result<(), DteError> {
    let target = document.find_by_id(id)?;
    let digest = digest(&document.canonicalize(target)?);
    let parent = document
        .parent(target)
        .ok_or_else(|| DteError::InvalidXml("the element to sign is detached".to_owned()))?;

    let mut reference = String::new();
    escape_attribute(&mut reference, id);

    let signed_info = format!(
        "<SignedInfo>\n\
         <CanonicalizationMethod Algorithm=\"http://www.w3.org/TR/2001/REC-xml-c14n-20010315\"/>\n\
         <SignatureMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#rsa-sha1\"/>\n\
         <Reference URI=\"#{reference}\">\n\
         <Transforms>\n\
         <Transform Algorithm=\"http://www.w3.org/TR/2001/REC-xml-c14n-20010315\"/>\n\
         </Transforms>\n\
         <DigestMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#sha1\"/>\n\
         <DigestValue>{digest}</DigestValue>\n\
         </Reference>\n\
         </SignedInfo>\n"
    );

    append_signature(document, parent, &signed_info, certificate)
}

/// Signs the whole document with an enveloped signature (`URI=""`), the form of the seed that
/// authenticates against SII.
///
/// # Errors
///
/// Returns [`DteError::InvalidXml`] without a root element, and [`DteError::Certificate`] when
/// the key cannot sign.
pub fn sign_root(
    document: &mut XmlDocument,
    certificate: &DigitalCertificate,
) -> Result<(), DteError> {
    let root = document.root_element()?;
    let digest = digest(&document.canonicalize(root)?);
    let signed_info = format!(
        "<SignedInfo xmlns=\"http://www.w3.org/2000/09/xmldsig#\">\n\
         <CanonicalizationMethod Algorithm=\"http://www.w3.org/TR/2001/REC-xml-c14n-20010315\"/>\n\
         <SignatureMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#rsa-sha1\"/>\n\
         <Reference URI=\"\">\n\
         <Transforms>\n\
         <Transform Algorithm=\"http://www.w3.org/2000/09/xmldsig#enveloped-signature\"/>\n\
         </Transforms>\n\
         <DigestMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#sha1\"/>\n\
         <DigestValue>{digest}</DigestValue>\n\
         </Reference>\n\
         </SignedInfo>"
    );

    append_signature(document, root, &signed_info, certificate)
}

/// Returns the Base64 SHA-1 of canonical bytes.
pub(super) fn digest(canonical: &[u8]) -> String {
    STANDARD.encode(Sha1::digest(canonical))
}

/// Appends a `Signature` with an empty value to `parent`, then signs its `SignedInfo` in place.
fn append_signature(
    document: &mut XmlDocument,
    parent: NodeId,
    signed_info: &str,
    certificate: &DigitalCertificate,
) -> Result<(), DteError> {
    let template = XmlDocument::parse(&format!(
        "<Signature xmlns=\"http://www.w3.org/2000/09/xmldsig#\">\n\
         {signed_info}\n\
         <SignatureValue></SignatureValue>\n\
         <KeyInfo>\n\
         <KeyValue>\n\
         <RSAKeyValue>\n\
         <Modulus>{}</Modulus>\n\
         <Exponent>{}</Exponent>\n\
         </RSAKeyValue>\n\
         </KeyValue>\n\
         <X509Data>\n\
         <X509Certificate>{}</X509Certificate>\n\
         </X509Data>\n\
         </KeyInfo>\n\
         </Signature>",
        certificate.modulus_base64(),
        certificate.exponent_base64(),
        certificate.certificate_base64(),
    ))?;

    let signature = document.import(parent, &template, template.root_element()?)?;
    let missing = || DteError::InvalidXml("the signature template is incomplete".to_owned());
    let signed_info = *document
        .children_named(signature, "SignedInfo")
        .first()
        .ok_or_else(missing)?;
    let value = *document
        .children_named(signature, "SignatureValue")
        .first()
        .ok_or_else(missing)?;

    let encoded = STANDARD.encode(certificate.sign(&document.canonicalize(signed_info)?)?);
    document.append_text(value, wrap(&encoded));

    Ok(())
}

/// Breaks Base64 into lines, every one ended by a line break.
fn wrap(encoded: &str) -> String {
    let mut wrapped = String::with_capacity(encoded.len() + encoded.len() / SIGNATURE_COLUMNS + 1);

    // Base64 is ASCII, so byte chunks are character chunks.
    for line in encoded.as_bytes().chunks(SIGNATURE_COLUMNS) {
        wrapped.extend(line.iter().copied().map(char::from));
        wrapped.push('\n');
    }

    wrapped
}
