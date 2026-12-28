//! `dte:make-fake-caf`: a CAF with a new key, for development.

use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laracrust_rut::Rut;
use laravel::console::{Console, clap};
use laravel::model::create;
use laravel::time::ToSpan;
use laravel::time::civil::Date;
use rsa::PrivateKey;
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use rsa::traits::PublicKeyParts;

use super::{allows_fake_assets, default_rut};
use crate::enums::DteType;
use crate::error::DteError;
use crate::models::{CafXml, SiiCaf};

/// Generate a dummy SII CAF XML file with structural tags and a new RSA key pair.
#[derive(clap::Parser)]
#[command(name = "dte:make-fake-caf")]
pub struct MakeFakeCaf {
    /// The RUT for the CAF, such as 76.123.456-0
    #[arg(long)]
    rut: Option<String>,
    /// The DTE type, such as 33 for invoices or 39 for receipts
    #[arg(long = "type", default_value = "33")]
    document_type: String,
    /// Starting folio number
    #[arg(long, default_value_t = 1)]
    from: u32,
    /// Ending folio number
    #[arg(long, default_value_t = 100)]
    to: u32,
    /// The path to save the XML CAF file
    #[arg(long)]
    file: Option<PathBuf>,
    /// Insert the CAF directly into the database
    #[arg(long)]
    db: bool,
}

#[laravel::console::command]
impl MakeFakeCaf {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !allows_fake_assets() {
            console.error("Fake CAF files cannot be made in production.");

            return Ok(1);
        }

        let Some(document_type) = self.document_type.parse().ok().and_then(DteType::from_code)
        else {
            console.error(format!(
                "Invalid DTE type provided: {}.",
                self.document_type
            ));

            return Ok(1);
        };

        if self.from == 0 || self.from > self.to {
            console.error("The folio range is invalid.");

            return Ok(1);
        }

        let rut = default_rut(self.rut.as_deref()).await?;
        console.info(format!(
            "Generating dummy CAF for RUT {rut} (Type: {}, Folios: {}-{})...",
            document_type.code(),
            self.from,
            self.to
        ));

        let today = crate::caf::today()?;
        // CAF keys are 1024 bits.
        let key = PrivateKey::new(&mut rand::rng(), 1024)
            .map_err(|_| DteError::Certificate("Failed to generate RSA key pair.".to_owned()))?;
        let xml = fake_caf(&rut, document_type, self.from, self.to, today, &key)?;

        if self.db {
            create!(SiiCaf {
                issuer: rut.clone(),
                document_type: document_type.code() as u8,
                folio_from: self.from,
                folio_to: self.to,
                folio_current: self.from,
                authorized_on: today,
                expires_on: Some(today.saturating_add(6.months())),
                xml: CafXml(xml.clone()),
            })
            .await?;
            console.info("Successfully inserted fake CAF into the database.");
        }

        if let Some(path) = &self.file {
            std::fs::write(path, &xml).map_err(|_| {
                DteError::InvalidCaf(format!("Failed to write CAF to {}.", path.display()))
            })?;
            console.info(format!(
                "Successfully created fake CAF at: {}",
                path.display()
            ));
        }

        if !self.db && self.file.is_none() {
            console.line(xml);
        }

        Ok(0)
    }
}

/// Writes a CAF around `key`, laid out as PHP does, with a placeholder SII signature that is
/// valid Base64 (PHP's own placeholder is not, and its parser rejects the file).
///
/// # Errors
///
/// Returns [`DteError::Certificate`] when the key cannot be encoded.
pub fn fake_caf(
    rut: &Rut,
    document_type: DteType,
    from: u32,
    to: u32,
    authorized_on: Date,
    key: &PrivateKey,
) -> Result<String, DteError> {
    let unreadable = |_| DteError::Certificate("Failed to encode the RSA key.".to_owned());
    let private_key = key.to_pkcs8_der().map_err(unreadable)?;
    let public_key = key
        .to_public_key()
        .to_public_key_der()
        .map_err(|_| DteError::Certificate("Failed to encode the RSA key.".to_owned()))?;

    let replacements = [
        ("{rut}", rut.format_basic()),
        ("{type}", document_type.code().to_string()),
        ("{from}", from.to_string()),
        ("{to}", to.to_string()),
        ("{date}", authorized_on.to_string()),
        (
            "{modulus}",
            STANDARD.encode(key.n().to_be_bytes_trimmed_vartime()),
        ),
        (
            "{exponent}",
            STANDARD.encode(key.e().to_be_bytes_trimmed_vartime()),
        ),
        ("{privateKey}", pem("PRIVATE KEY", private_key.as_bytes())),
        ("{publicKey}", pem("PUBLIC KEY", public_key.as_bytes())),
    ];

    Ok(replacements.iter().fold(
        include_str!("../../resources/stubs/FakeCaf.xml").to_owned(),
        |xml, (placeholder, value)| xml.replace(placeholder, value),
    ))
}

/// Armors DER in lines of 64 characters, each ended by a newline, as OpenSSL writes PEM.
fn pem(label: &str, der: &[u8]) -> String {
    let body = STANDARD.encode(der);
    let lines: String = body
        .as_bytes()
        .chunks(64)
        .flat_map(|line| line.iter().map(|&byte| char::from(byte)).chain(['\n']))
        .collect();

    format!("-----BEGIN {label}-----\n{lines}-----END {label}-----\n")
}
