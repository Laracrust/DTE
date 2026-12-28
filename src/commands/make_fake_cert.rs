//! `dte:make-fake-cert`: a self-signed PKCS#12 certificate, for development.

use std::time::Duration;

use laracrust_rut::Rut;
use laravel::console::{Console, clap};
use laravel::storage;
use p12_keystore::{
    Certificate as P12Certificate, KeyStore, KeyStoreEntry, PrivateKey as P12Key, PrivateKeyChain,
};
use rsa::PrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use sha1::Sha1;
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::builder::{Builder, CertificateBuilder};
use x509_cert::certificate::TbsCertificate;
use x509_cert::der::asn1::UtcTime;
use x509_cert::der::{Decode, Encode};
use x509_cert::ext::Extension;
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfo, SubjectPublicKeyInfoRef};
use x509_cert::time::{Time, Validity};

use super::{allows_fake_assets, default_rut, resolved_issuer};
use crate::config::DteConfig;
use crate::error::DteError;

/// Three years, as PHP makes it.
const LIFETIME: Duration = Duration::from_secs(365 * 3 * 24 * 60 * 60);

/// Generate a self-signed dummy PKCS#12 (.p12) certificate for local and testing environments.
#[derive(clap::Parser)]
#[command(name = "dte:make-fake-cert")]
pub struct MakeFakeCertificate {
    /// The RUT for the certificate (defaults to the company, else a dummy one)
    #[arg(long)]
    rut: Option<String>,
    /// The storage disk to save the certificate on
    #[arg(long)]
    disk: Option<String>,
    /// The path to save the certificate at
    #[arg(long)]
    path: Option<String>,
    /// The password of the certificate (defaults to the configured one, else `secret`)
    #[arg(long)]
    password: Option<String>,
}

#[laravel::console::command]
impl MakeFakeCertificate {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !allows_fake_assets() {
            console.error("Fake certificates cannot be made in production.");

            return Ok(1);
        }

        let rut = default_rut(self.rut.as_deref()).await?;
        let config = laravel::config();
        let certificate = &config.section::<DteConfig>().certificate;
        // An empty option falls back too, as PHP's `?:` does.
        let choose = |option: Option<String>, configured: Option<&String>, default: &str| {
            option
                .filter(|value| !value.is_empty())
                .or_else(|| configured.filter(|value| !value.is_empty()).cloned())
                .unwrap_or_else(|| default.to_owned())
        };
        let disk = choose(self.disk, Some(&certificate.disk), "local");
        let path = choose(self.path, Some(&certificate.path), "dte/certificate.p12");
        let password = choose(self.password, certificate.password.as_ref(), "secret");

        console.info(format!(
            "Generating dummy certificate for {}...",
            rut.format()
        ));

        let issuer = resolved_issuer(Some(rut.clone())).await?;
        let organization = issuer
            .as_ref()
            .map_or_else(|| config.app.name.clone(), |issuer| issuer.name.clone());
        let email = issuer
            .and_then(|issuer| issuer.email)
            .filter(|email| !email.is_empty())
            .unwrap_or_else(|| config.mail.from.email().to_owned());

        let pkcs12 = fake_certificate(&rut, &organization, &email, &password)?;
        storage::disk(&disk)?.put(&path, pkcs12).await?;

        console.info(format!(
            "Successfully created fake certificate at disk {disk}: {path}"
        ));
        console.info(format!("Password: {password}"));

        Ok(0)
    }
}

/// Makes the PKCS#12 bytes of a new 2048-bit key with a self-signed certificate, valid for three
/// years, that names the RUT and company.
///
/// # Errors
///
/// Returns [`DteError::Certificate`], without the password, when a part cannot be made.
pub fn fake_certificate(
    rut: &Rut,
    organization: &str,
    email: &str,
    password: &str,
) -> Result<Vec<u8>, DteError> {
    let failed = |step: &str| DteError::Certificate(format!("Failed to {step}."));

    let key =
        PrivateKey::new(&mut rand::rng(), 2048).map_err(|_| failed("generate private key"))?;
    let public_der = key
        .to_public_key()
        .to_public_key_der()
        .map_err(|_| failed("generate private key"))?;
    let public_key = SubjectPublicKeyInfo::from_der(public_der.as_bytes())
        .map_err(|_| failed("generate private key"))?;

    let now = Duration::from_secs(laravel::now().timestamp().as_second().unsigned_abs());
    let time = |since_epoch: Duration| {
        UtcTime::from_unix_duration(since_epoch)
            .map(Time::UtcTime)
            .map_err(|_| failed("sign certificate"))
    };
    let serial = SerialNumber::generate(&mut rand::rng());
    let profile = SelfSigned(subject(rut, organization, email)?);
    let validity = Validity::new(time(now)?, time(now + LIFETIME)?);

    let certificate = CertificateBuilder::new(profile, serial, validity, public_key)
        .and_then(|builder| builder.build(&SigningKey::<Sha1>::new(key.clone())))
        .map_err(|_| failed("sign certificate"))?
        .to_der()
        .map_err(|_| failed("sign certificate"))?;

    let export = || failed("export PKCS#12");
    let key_der = key.to_pkcs8_der().map_err(|_| export())?;
    let chain = PrivateKeyChain::new(
        rut.format_basic(),
        P12Key::from_der(key_der.as_bytes()).map_err(|_| export())?,
        [P12Certificate::from_der(&certificate).map_err(|_| export())?],
    );
    let mut store = KeyStore::new();
    store.add_entry("dte", KeyStoreEntry::PrivateKeyChain(chain));

    store.writer(password).write().map_err(|_| export())
}

/// The distinguished name PHP puts in the certificate.
fn subject(rut: &Rut, organization: &str, email: &str) -> Result<Name, DteError> {
    // RFC 4514 lists the attributes from the last to the first.
    let attributes = [
        ("emailAddress", email.to_owned()),
        ("serialNumber", rut.format_basic()),
        ("CN", "LARAVEL DEVELOPMENT FAKE CERTIFICATE".to_owned()),
        ("O", organization.to_owned()),
        ("L", "Santiago".to_owned()),
        ("ST", "RM".to_owned()),
        ("C", "CL".to_owned()),
    ];
    let name: Vec<String> = attributes
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{key}={}", escape(value)))
        .collect();

    name.join(",")
        .parse()
        .map_err(|_| DteError::Certificate("Failed to generate CSR.".to_owned()))
}

/// Backslash-escapes the characters RFC 4514 reserves in an attribute value.
fn escape(value: &str) -> String {
    let last = value.chars().count() - 1;

    value
        .chars()
        .enumerate()
        .flat_map(|(index, character)| {
            let reserved = matches!(character, ',' | '+' | '"' | '\\' | '<' | '>' | ';')
                || (index == 0 && matches!(character, ' ' | '#'))
                || (index == last && character == ' ');

            reserved.then_some('\\').into_iter().chain([character])
        })
        .collect()
}

/// A certificate issued by its own subject, without extensions, like `openssl_csr_sign` without
/// a configuration.
struct SelfSigned(Name);

impl BuilderProfile for SelfSigned {
    fn get_issuer(&self, subject: &Name) -> Name {
        subject.clone()
    }

    fn get_subject(&self) -> Name {
        self.0.clone()
    }

    fn build_extensions(
        &self,
        _spk: SubjectPublicKeyInfoRef<'_>,
        _issuer_spk: SubjectPublicKeyInfoRef<'_>,
        _tbs: &TbsCertificate,
    ) -> Result<Vec<Extension>, x509_cert::builder::Error> {
        Ok(Vec::new())
    }
}
