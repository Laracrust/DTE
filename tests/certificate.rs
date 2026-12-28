//! Opening PKCS#12 certificates and the default resolver.

mod common;

use laracrust_dte::{CertificateResolver, DigitalCertificate, DteError, Rut};
use laravel::Application;
use laravel::storage;
use p12_keystore::{KeyStore, Pkcs12ImportPolicy};

const LEGACY: &[u8] = include_bytes!("fixtures/static/user_password_is_password.pfx");

/// The fixture rewritten with today's PKCS#12 algorithms.
fn modern(password: &str) -> Vec<u8> {
    KeyStore::from_pkcs12(LEGACY, "password", Pkcs12ImportPolicy::Relaxed)
        .unwrap()
        .writer(password)
        .write()
        .unwrap()
}

#[test]
fn legacy_and_modern_files_open_the_same_certificate() {
    let legacy = DigitalCertificate::from_pkcs12(LEGACY, "password").unwrap();
    let modern = DigitalCertificate::from_pkcs12(&modern("other"), "other").unwrap();

    assert_eq!(legacy.certificate_base64(), modern.certificate_base64());
    assert_eq!(legacy.sign(b"data").unwrap(), modern.sign(b"data").unwrap());
    assert_eq!(legacy.exponent_base64(), "AQAB");
    assert!(legacy.modulus_base64().starts_with("s4xlbaMp"));
}

#[test]
fn the_validity_dates_are_read() {
    let certificate = DigitalCertificate::from_pkcs12(LEGACY, "password").unwrap();

    assert_eq!(certificate.valid_from().to_string(), "2020-06-01T00:00:01Z");
    assert_eq!(certificate.valid_to().to_string(), "2030-06-01T00:00:01Z");
    assert!(certificate.is_valid_at(certificate.valid_to()));
    assert!(!certificate.is_valid_at("2031-01-01T00:00:00Z".parse().unwrap()));
}

#[test]
fn a_wrong_password_is_reported_without_it() {
    for bytes in [LEGACY.to_vec(), modern("secret"), b"garbage".to_vec()] {
        let error = DigitalCertificate::from_pkcs12(&bytes, "hunter2").unwrap_err();

        assert!(matches!(error, DteError::Certificate(_)));
        assert!(error.to_string().contains("wrong password"));
        assert!(!format!("{error:?}").contains("hunter2"));
    }
}

#[test]
fn debug_hides_the_key_and_the_certificate() {
    let certificate = DigitalCertificate::from_pkcs12(LEGACY, "password").unwrap();
    let debug = format!("{certificate:?}");

    assert!(debug.starts_with("DigitalCertificate { valid_from"));
    assert!(!debug.contains("MII") && !debug.contains("key"));
}

#[laravel::test(app = common::create_with_certificate_password)]
async fn the_default_resolver_reads_the_configured_disk(_app: Application) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    let resolver = laravel::resolve::<dyn CertificateResolver>().await?;
    let rut = Rut::from_num(11_111_111);

    assert!(resolver.certificate(rut.clone()).await?.is_none());

    disk.put("dte/certificate.p12", LEGACY).await?;

    assert!(resolver.certificate(rut).await?.is_some());
    Ok(())
}
