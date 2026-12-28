//! Reading and checking the XML SII hands out for a folio range.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laracrust_rut::Rut;
use laravel::time::civil::Date;
use rsa::traits::PublicKeyParts;

use crate::encoding::from_latin1;
use crate::enums::DteType;
use crate::error::DteError;
use crate::xml::{NodeId, XmlDocument, private_key_from_pem};

/// The checked contents of a CAF.
///
/// `Debug` hides the file and the private key.
#[derive(Clone)]
pub struct CafData {
    /// Company that owns the range.
    pub issuer: Rut,
    /// Kind of document.
    pub document_type: DteType,
    /// First folio.
    pub folio_from: u32,
    /// Last folio.
    pub folio_to: u32,
    /// Date SII authorized it.
    pub authorized_on: Date,
    /// The XML as given.
    pub xml: String,
    /// RSA modulus in Base64.
    pub public_key_modulus: String,
    /// RSA exponent in Base64.
    pub public_key_exponent: String,
    /// RSA private key in PEM.
    pub private_key: String,
    /// SII signature in Base64; SII's public key is not published, so it is not verified.
    pub signature: String,
}

impl fmt::Debug for CafData {
    /// Writes the range and hides the secrets.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CafData")
            .field("issuer", &self.issuer)
            .field("document_type", &self.document_type)
            .field("folio_from", &self.folio_from)
            .field("folio_to", &self.folio_to)
            .field("authorized_on", &self.authorized_on)
            .finish_non_exhaustive()
    }
}

impl CafData {
    /// Parses a downloaded authorization or a bare `CAF` wrapper with its `RSASK`.
    ///
    /// The range, the date, the issuer and that the private key belongs to the advertised public
    /// key are checked.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidCaf`] for the first broken rule, and [`DteError::InvalidXml`]
    /// for malformed XML.
    pub fn parse(xml: &str) -> Result<Self, DteError> {
        let document = XmlDocument::parse(xml)?;
        let caf = document
            .find_by_name("CAF")
            .first()
            .copied()
            .ok_or_else(|| invalid("The XML document does not contain a CAF node."))?;
        let reader = Reader {
            document: &document,
            scope: caf,
        };

        let folio_from = reader.integer(&["DA", "RNG", "D"])?;
        let folio_to = reader.integer(&["DA", "RNG", "H"])?;

        if folio_from > folio_to {
            return Err(invalid("The CAF folio range is invalid."));
        }

        let issuer = Rut::parse(&reader.element(&["DA", "RE"])?)
            .map_err(|_| invalid("The CAF element [.//DA/RE] is not a RUT."))?;
        let document_type = DteType::from_code(reader.integer(&["DA", "TD"])?)
            .ok_or_else(|| invalid("The CAF document type is not supported."))?;
        let authorized_on = reader.date(&["DA", "FA"])?;
        let signature = reader.base64(&["FRMA"], "SII signature")?;
        let public_key_modulus = reader.base64(&["DA", "RSAPK", "M"], "RSA public-key modulus")?;
        let public_key_exponent =
            reader.base64(&["DA", "RSAPK", "E"], "RSA public-key exponent")?;
        let private_key = private_key(&document)?;

        check_key_pair(&private_key, &public_key_modulus, &public_key_exponent)?;

        Ok(Self {
            issuer,
            document_type,
            folio_from,
            folio_to,
            authorized_on,
            xml: xml.to_owned(),
            public_key_modulus,
            public_key_exponent,
            private_key,
            signature,
        })
    }

    /// Turns the bytes of a CAF file into text, by the encoding its declaration names.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidCaf`] for bytes that are neither ISO-8859-1 nor UTF-8.
    pub fn decode(bytes: &[u8]) -> Result<String, DteError> {
        let head = &bytes[..bytes.iter().position(|&byte| byte == b'>').unwrap_or(0)];

        if from_latin1(head)
            .to_ascii_uppercase()
            .contains("ISO-8859-1")
        {
            return Ok(from_latin1(bytes));
        }

        String::from_utf8(bytes.to_vec()).map_err(|_| invalid("The CAF file is not UTF-8."))
    }
}

/// Reads required elements below the `CAF` node.
struct Reader<'a> {
    document: &'a XmlDocument,
    scope: NodeId,
}

impl Reader<'_> {
    /// Returns the trimmed text at a path such as `DA/RE`, searched at any depth.
    fn element(&self, path: &[&str]) -> Result<String, DteError> {
        let value = find(self.document, self.scope, path)
            .map(|node| self.document.text(node).trim().to_owned())
            .unwrap_or_default();

        // PHP treats "0" as missing too.
        if value.is_empty() || value == "0" {
            return Err(invalid(format!(
                "The CAF element [.//{}] is missing.",
                path.join("/")
            )));
        }

        Ok(value)
    }

    /// Returns a required positive integer.
    fn integer(&self, path: &[&str]) -> Result<u32, DteError> {
        let value = self.element(path)?;

        value
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| value.parse().ok())
            .flatten()
            .ok_or_else(|| {
                invalid(format!(
                    "The CAF element [.//{}] must be a positive integer.",
                    path.join("/")
                ))
            })
    }

    /// Returns a date written exactly as `YYYY-MM-DD`.
    fn date(&self, path: &[&str]) -> Result<Date, DteError> {
        let value = self.element(path)?;

        value
            .parse::<Date>()
            .ok()
            .filter(|date| date.to_string() == value)
            .ok_or_else(|| {
                invalid(format!(
                    "The CAF element [.//{}] must use YYYY-MM-DD format.",
                    path.join("/")
                ))
            })
    }

    /// Returns an element that must be Base64, as written.
    fn base64(&self, path: &[&str], name: &str) -> Result<String, DteError> {
        let value = self.element(path)?;
        decode_base64(&value)
            .ok_or_else(|| invalid(format!("The CAF {name} is not valid Base64.")))?;

        Ok(value)
    }
}

/// Finds the first element below `scope` that matches the path: the first name at any depth, the
/// rest as direct children.
fn find(document: &XmlDocument, scope: NodeId, path: &[&str]) -> Option<NodeId> {
    let (first, rest) = path.split_first()?;

    document
        .find_by_name(first)
        .into_iter()
        .filter(|&node| is_below(document, node, scope))
        .find_map(|node| {
            rest.iter().try_fold(node, |parent, name| {
                document.children_named(parent, name).first().copied()
            })
        })
}

/// Returns whether `node` is a descendant of `scope`.
fn is_below(document: &XmlDocument, node: NodeId, scope: NodeId) -> bool {
    std::iter::successors(document.parent(node), |&parent| document.parent(parent))
        .any(|parent| parent == scope)
}

/// Returns the `RSASK` key in PEM, adding the armor to a bare Base64 body.
fn private_key(document: &XmlDocument) -> Result<String, DteError> {
    let key = document
        .find_by_name("RSASK")
        .first()
        .map(|&node| document.text(node).trim().to_owned())
        .filter(|key| !key.is_empty())
        .ok_or_else(|| invalid("The CAF element [//RSASK] is missing."))?;

    if key.contains("-----BEGIN") {
        return Ok(key);
    }

    let body: Vec<char> = key.chars().filter(|c| !c.is_whitespace()).collect();
    let lines: Vec<String> = body.chunks(64).map(|line| line.iter().collect()).collect();

    Ok(format!(
        "-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----",
        lines.join("\n")
    ))
}

/// Refuses a key that cannot be read or whose public half differs from the advertised one.
fn check_key_pair(pem: &str, modulus: &str, exponent: &str) -> Result<(), DteError> {
    let key =
        private_key_from_pem(pem).map_err(|_| invalid("The CAF RSA private key is invalid."))?;
    let matches = |part: Vec<u8>, advertised: &str| decode_base64(advertised) == Some(part);

    if !matches(key.n().to_be_bytes_trimmed_vartime().into(), modulus)
        || !matches(key.e().to_be_bytes_trimmed_vartime().into(), exponent)
    {
        return Err(invalid(
            "The CAF RSA private key does not match its public key.",
        ));
    }

    Ok(())
}

/// Decodes Base64 that may be wrapped over lines.
fn decode_base64(value: &str) -> Option<Vec<u8>> {
    let compact: String = value.chars().filter(|c| !c.is_ascii_whitespace()).collect();

    STANDARD.decode(compact).ok()
}

/// Builds the error of a broken CAF rule.
fn invalid(message: impl Into<String>) -> DteError {
    DteError::InvalidCaf(message.into())
}
