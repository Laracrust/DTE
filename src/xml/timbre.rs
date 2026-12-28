//! The stamp signature (`FRMT`), which SII computes over a flattened `DD` rather than C14N.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rsa::PrivateKey;
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use sha1::Sha1;

use super::document::{NodeId, XmlDocument};
use super::writer::{XmlWriter, escape_text};
use crate::error::DteError;

/// Reads the RSA key of a folio authorization, PKCS#1 or PKCS#8 PEM.
///
/// # Errors
///
/// Returns [`DteError::Certificate`], without the key, when it cannot be read.
pub fn private_key_from_pem(pem: &str) -> Result<PrivateKey, DteError> {
    let unreadable = || DteError::Certificate("Unable to parse the private key.".to_owned());
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = STANDARD.decode(body).map_err(|_| unreadable())?;

    PrivateKey::from_pkcs1_der(&der)
        .or_else(|_| PrivateKey::from_pkcs8_der(&der))
        .map_err(|_| unreadable())
}

/// Signs the `DD` element of a stamp with the key of its folio authorization, as unwrapped
/// Base64.
///
/// The bytes signed follow the PHP package: namespaces dropped, ISO-8859-1 with `?` for what it
/// cannot hold, and no whitespace between tags.
///
/// # Errors
///
/// Returns [`DteError::InvalidXml`] when `details` is not a `DD`, and [`DteError::Certificate`]
/// when the key cannot sign.
pub fn sign_timbre(
    document: &XmlDocument,
    details: NodeId,
    private_key_pem: &str,
) -> Result<String, DteError> {
    if document.name(details) != Some("DD") {
        return Err(DteError::InvalidXml(
            "The TED signature must target a DD element.".to_owned(),
        ));
    }

    let mut writer = XmlWriter::new();
    write_plain(document, details, &mut writer);

    let bytes: Vec<u8> = join_tags(&writer.finish())
        .chars()
        .map(|character| u8::try_from(character).unwrap_or(b'?'))
        .collect();

    let signature = SigningKey::<Sha1>::new(private_key_from_pem(private_key_pem)?)
        .try_sign(&bytes)
        .map_err(|_| DteError::Certificate("Failed to sign data with private key.".to_owned()))?;

    Ok(STANDARD.encode(signature.to_bytes()))
}

/// Copies elements, attributes and text by local name, leaving namespaces and comments behind.
fn write_plain(document: &XmlDocument, node: NodeId, writer: &mut XmlWriter) {
    let Some(name) = document.name(node) else {
        return;
    };
    writer.start(name);
    document
        .tree
        .for_each_attribute_full(node, |_, _, local, value| {
            writer.attribute(local, value);
        });

    for child in document.tree.children(node) {
        if let Some(text) = document.tree.text_content(child) {
            let mut escaped = String::new();
            escape_text(&mut escaped, text);
            writer.raw(&escaped);
        } else {
            write_plain(document, child, writer);
        }
    }

    writer.end();
}

/// Removes the whitespace that stands alone between `>` and `<`.
fn join_tags(xml: &str) -> String {
    let mut joined = String::with_capacity(xml.len());
    let mut rest = xml;

    // `<` and `>` are escaped in text and attributes, so every one of them belongs to a tag.
    while let Some(end) = rest.find('>') {
        joined.push_str(&rest[..=end]);
        rest = &rest[end + 1..];

        let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{b}');
        if trimmed.starts_with('<') {
            rest = trimmed;
        }
    }

    joined.push_str(rest);
    joined
}
