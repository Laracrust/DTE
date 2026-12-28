//! Signature checks that resist signature wrapping.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rsa::PublicKey;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier as _;
use sha1::Sha1;
use x509_cert::Certificate;
use x509_cert::der::{Decode, Encode};

use super::SIGNATURE_NAMESPACE;
use super::document::{NodeId, XmlDocument};
use super::signer::digest;

/// Which check of a signature failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignatureFailure {
    /// There is no signature, or none for the requested element.
    #[error("XMLDSig signature is missing.")]
    Missing,
    /// Two elements share an ID, so a reference is ambiguous.
    #[error("an ID is used by more than one element.")]
    DuplicateId,
    /// More than one signature claims the element.
    #[error("more than one XMLDSig signature covers the element.")]
    Ambiguous,
    /// `SignedInfo` or its single reference is missing.
    #[error("XMLDSig reference is missing.")]
    MissingReference,
    /// The reference points nowhere, or at an element the signature does not stand beside.
    #[error("XMLDSig reference does not cover the element it names.")]
    Misplaced,
    /// The element does not hash to the digest value.
    #[error("XMLDSig digest reference does not match.")]
    Digest,
    /// No usable certificate travels in `KeyInfo`.
    #[error("X509 certificate is missing from KeyInfo.")]
    MissingCertificate,
    /// The signature value does not match the signed info.
    #[error("XMLDSig signature verification failed.")]
    Value,
}

/// Verifies one signature and returns the element it covers; read the data from that node.
///
/// With `id`, the signature that references it is checked; without, the first of the document.
/// The signature must stand beside the element (inside it for `URI=""`). A document embedded in an
/// envelope is also checked as it stood alone, which is how SII documents are signed. The
/// certificate is the one in `KeyInfo`: this proves integrity, not who signed.
///
/// # Errors
///
/// Returns the first [`SignatureFailure`].
pub fn verify(document: &XmlDocument, id: Option<&str>) -> Result<NodeId, SignatureFailure> {
    Verifier::new(document)?.verify(id)
}

/// The IDs and signatures of a document, read once so that checking many signatures of one
/// document does not scan it for each.
pub(crate) struct Verifier<'a> {
    pub(crate) document: &'a XmlDocument,
    ids: HashMap<&'a str, NodeId>,
    first: Option<NodeId>,
    by_uri: HashMap<&'a str, Vec<NodeId>>,
}

impl<'a> Verifier<'a> {
    /// Indexes `document`, refusing a repeated ID.
    pub(crate) fn new(document: &'a XmlDocument) -> Result<Self, SignatureFailure> {
        let mut index = Self {
            document,
            ids: HashMap::new(),
            first: None,
            by_uri: HashMap::new(),
        };

        for node in document.elements() {
            if let Some(id) = document.attribute(node, "ID")
                && index.ids.insert(id, node).is_some()
            {
                return Err(SignatureFailure::DuplicateId);
            }
            if document.name(node) != Some("Signature")
                || document.namespace(node) != Some(SIGNATURE_NAMESPACE)
            {
                continue;
            }
            index.first.get_or_insert(node);
            if let Ok((_, found)) = reference(document, node)
                && let Some(uri) = document.attribute(found, "URI")
            {
                index.by_uri.entry(uri).or_default().push(node);
            }
        }

        Ok(index)
    }

    /// Does what [`verify`] does.
    pub(crate) fn verify(&self, id: Option<&str>) -> Result<NodeId, SignatureFailure> {
        let document = self.document;
        let signature = match id {
            None => self.first.ok_or(SignatureFailure::Missing)?,
            Some(id) => match self
                .by_uri
                .get(format!("#{id}").as_str())
                .map(Vec::as_slice)
            {
                Some([signature]) => *signature,
                Some(_) => return Err(SignatureFailure::Ambiguous),
                None => return Err(SignatureFailure::Missing),
            },
        };

        let (signed_info, reference) = reference(document, signature)?;
        let uri = document
            .attribute(reference, "URI")
            .ok_or(SignatureFailure::MissingReference)?;
        let parent = document
            .parent(signature)
            .ok_or(SignatureFailure::Misplaced)?;

        let target = if uri.is_empty() {
            let root = document
                .root_element()
                .map_err(|_| SignatureFailure::Misplaced)?;
            if parent != root {
                return Err(SignatureFailure::Misplaced);
            }
            root
        } else {
            let target = uri
                .strip_prefix('#')
                .and_then(|id| self.ids.get(id).copied())
                .ok_or(SignatureFailure::Misplaced)?;
            if document.parent(target) != Some(parent) {
                return Err(SignatureFailure::Misplaced);
            }
            target
        };

        let expected = only(document, reference, "DigestValue")
            .map(|node| document.text(node))
            .ok_or(SignatureFailure::MissingReference)?;
        let value = only(document, signature, "SignatureValue")
            .and_then(|node| decode(&document.text(node)))
            .ok_or(SignatureFailure::Value)?;
        let key = public_key(document, signature).ok_or(SignatureFailure::MissingCertificate)?;

        let checked = Checked {
            target,
            signed_info,
            enveloped: uri.is_empty().then_some(signature),
            expected: expected.trim(),
            value: &value,
            key: &key,
        };

        let failure = match checked.run(document) {
            Ok(()) => return Ok(target),
            Err(failure) => failure,
        };

        match standalone(document, signature, uri) {
            Some((alone, target, signed_info))
                if checked_alone(&checked, &alone, target, signed_info) =>
            {
                Ok(checked.target)
            }
            _ => Err(failure),
        }
    }
}

/// What one signature claims, ready to be recomputed.
struct Checked<'a> {
    target: NodeId,
    signed_info: NodeId,
    enveloped: Option<NodeId>,
    expected: &'a str,
    value: &'a [u8],
    key: &'a VerifyingKey<Sha1>,
}

impl Checked<'_> {
    /// Recomputes the digest and checks the signature value over `SignedInfo`.
    fn run(&self, document: &XmlDocument) -> Result<(), SignatureFailure> {
        let canonical = match self.enveloped {
            Some(signature) => document.canonicalize_document(Some(signature)),
            None => document.canonicalize(self.target),
        }
        .map_err(|_| SignatureFailure::Digest)?;

        if digest(&canonical) != self.expected {
            return Err(SignatureFailure::Digest);
        }

        let signed_info = document
            .canonicalize(self.signed_info)
            .map_err(|_| SignatureFailure::Value)?;
        let signature = Signature::try_from(self.value).map_err(|_| SignatureFailure::Value)?;

        self.key
            .verify(&signed_info, &signature)
            .map_err(|_| SignatureFailure::Value)
    }
}

/// Runs the checks of `checked` on the same nodes of the standalone copy.
fn checked_alone(
    checked: &Checked<'_>,
    alone: &XmlDocument,
    target: NodeId,
    signed_info: NodeId,
) -> bool {
    Checked {
        target,
        signed_info,
        enveloped: None,
        ..*checked
    }
    .run(alone)
    .is_ok()
}

/// Copies the `DTE` that holds the signature, without the namespaces of the envelope around it,
/// and finds the signed element and the `SignedInfo` in the copy.
fn standalone(
    document: &XmlDocument,
    signature: NodeId,
    uri: &str,
) -> Option<(XmlDocument, NodeId, NodeId)> {
    let dte = document.parent(signature)?;

    // With a second signature here, the copy could check one SignedInfo against another's digest.
    if document.name(dte) != Some("DTE")
        || document.parent(dte) == Some(document.tree.root())
        || only(document, dte, "Signature") != Some(signature)
    {
        return None;
    }

    // Written out without its ancestors, the element reads as it did when it was signed.
    let alone = XmlDocument::parse(&document.node_to_xml(dte)).ok()?;

    let target = alone.find_by_id(uri.strip_prefix('#')?).ok()?;
    let signature = only(&alone, alone.root_element().ok()?, "Signature")?;
    let signed_info = only(&alone, signature, "SignedInfo")?;

    Some((alone, target, signed_info))
}

/// Returns the only child of `node` with the name.
fn only(document: &XmlDocument, node: NodeId, name: &str) -> Option<NodeId> {
    match document.children_named(node, name).as_slice() {
        [child] => Some(*child),
        _ => None,
    }
}

/// Returns the `SignedInfo` of a signature and its only `Reference`.
fn reference(
    document: &XmlDocument,
    signature: NodeId,
) -> Result<(NodeId, NodeId), SignatureFailure> {
    let signed_info =
        only(document, signature, "SignedInfo").ok_or(SignatureFailure::MissingReference)?;
    let reference =
        only(document, signed_info, "Reference").ok_or(SignatureFailure::MissingReference)?;

    Ok((signed_info, reference))
}

/// Decodes Base64 that may be wrapped in lines.
fn decode(text: &str) -> Option<Vec<u8>> {
    let compact: String = text.split_ascii_whitespace().collect();

    STANDARD.decode(compact).ok()
}

/// Reads the public key of the certificate in the signature's `KeyInfo`.
fn public_key(document: &XmlDocument, signature: NodeId) -> Option<VerifyingKey<Sha1>> {
    let key_info = only(document, signature, "KeyInfo")?;
    let data = only(document, key_info, "X509Data")?;
    let encoded = *document.children_named(data, "X509Certificate").first()?;
    let der = decode(&document.text(encoded))?;
    let certificate = Certificate::from_der(&der).ok()?;
    let info = certificate
        .tbs_certificate()
        .subject_public_key_info()
        .to_der()
        .ok()?;

    PublicKey::from_public_key_der(&info)
        .ok()
        .map(VerifyingKey::new)
}
