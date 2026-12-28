//! XML writing, parsing, canonicalization, signatures and XSD validation.

mod document;
mod signer;
mod timbre;
mod verifier;
mod writer;
mod xsd;

pub use document::{NodeId, XmlDocument};
pub use signer::{sign, sign_root};
pub use timbre::{private_key_from_pem, sign_timbre};
pub(crate) use verifier::Verifier;
pub use verifier::{SignatureFailure, verify};
pub use writer::XmlWriter;
pub use xsd::XsdValidator;

/// Namespace of XML signatures.
pub const SIGNATURE_NAMESPACE: &str = "http://www.w3.org/2000/09/xmldsig#";

/// Namespace of SII documents.
pub const SII_NAMESPACE: &str = "http://www.sii.cl/SiiDte";
