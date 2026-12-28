//! A PKCS#12 certificate, opened once.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::time::Timestamp;
use p12_keystore::{KeyStore, Pkcs12ImportPolicy};
use rsa::PrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::traits::PublicKeyParts;
use sha1::Sha1;
use x509_cert::Certificate;
use x509_cert::der::Decode;

use crate::error::DteError;

/// The key and certificate of a taxpayer, read from a PKCS#12 file.
///
/// `Debug` shows only the validity dates.
#[derive(Clone)]
pub struct DigitalCertificate {
    der: Vec<u8>,
    key: PrivateKey,
    valid_from: Timestamp,
    valid_to: Timestamp,
}

impl DigitalCertificate {
    /// Opens the bytes of a PKCS#12 file, legacy (RC2, 3DES) or modern.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::Certificate`] for a wrong password or a damaged file, and for one
    /// without an RSA key and its certificate. No message carries the password.
    pub fn from_pkcs12(pkcs12: &[u8], password: &str) -> Result<Self, DteError> {
        let failed = |reason: &str| DteError::Certificate(reason.to_owned());
        let unreadable =
            || failed("Unable to read the PKCS#12 certificate: wrong password or damaged file.");

        let store = KeyStore::from_pkcs12(pkcs12, password, Pkcs12ImportPolicy::Relaxed)
            .map_err(|_| unreadable())?;
        let chain = store.private_key_chain().map(|(_, chain)| chain);
        let (key, leaf) = chain
            .and_then(|chain| Some((chain.key(), chain.certs().first()?)))
            .ok_or_else(|| {
                failed("The PKCS#12 certificate does not contain a certificate and private key.")
            })?;

        let key = PrivateKey::from_pkcs8_der(key.as_der())
            .map_err(|_| failed("Unable to extract the certificate RSA private key."))?;
        let der = leaf.as_der().to_vec();
        let parsed = Certificate::from_der(&der)
            .map_err(|_| failed("Unable to parse the X.509 certificate metadata."))?;
        let validity = parsed.tbs_certificate().validity();
        let moment = |seconds: u64| {
            i64::try_from(seconds)
                .ok()
                .and_then(|seconds| Timestamp::from_second(seconds).ok())
                .ok_or_else(|| failed("Unable to parse the X.509 certificate metadata."))
        };

        Ok(Self {
            valid_from: moment(validity.not_before.to_unix_duration().as_secs())?,
            valid_to: moment(validity.not_after.to_unix_duration().as_secs())?,
            der,
            key,
        })
    }

    /// Returns the moment the certificate starts to be valid.
    #[must_use]
    pub fn valid_from(&self) -> Timestamp {
        self.valid_from
    }

    /// Returns the moment the certificate expires.
    #[must_use]
    pub fn valid_to(&self) -> Timestamp {
        self.valid_to
    }

    /// Returns whether `moment` falls within the validity dates.
    #[must_use]
    pub fn is_valid_at(&self, moment: Timestamp) -> bool {
        self.valid_from <= moment && moment <= self.valid_to
    }

    /// Returns the DER certificate in unwrapped Base64, as `X509Certificate` holds it.
    #[must_use]
    pub fn certificate_base64(&self) -> String {
        STANDARD.encode(&self.der)
    }

    /// Returns the RSA modulus in Base64.
    #[must_use]
    pub fn modulus_base64(&self) -> String {
        STANDARD.encode(self.key.n().to_be_bytes_trimmed_vartime())
    }

    /// Returns the RSA public exponent in Base64.
    #[must_use]
    pub fn exponent_base64(&self) -> String {
        STANDARD.encode(self.key.e().to_be_bytes_trimmed_vartime())
    }

    /// Signs `data` with PKCS#1 v1.5 and SHA-1.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::Certificate`] when the key cannot sign.
    pub fn sign(&self, data: &[u8]) -> Result<Vec<u8>, DteError> {
        SigningKey::<Sha1>::new(self.key.clone())
            .try_sign(data)
            .map(|signature| signature.to_vec())
            .map_err(|_| DteError::Certificate("Failed to sign data with private key.".to_owned()))
    }
}

impl fmt::Debug for DigitalCertificate {
    /// Writes the validity and hides the key and the certificate.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DigitalCertificate")
            .field("valid_from", &self.valid_from)
            .field("valid_to", &self.valid_to)
            .finish_non_exhaustive()
    }
}
