//! Application factories, canned SII answers and request helpers.

use std::sync::Arc;

use async_trait::async_trait;
use laracrust_dte::contracts::CertificateResolver;
use laracrust_dte::models::{SiiDte, SiiDteEnvelope, SiiIecv, SiiInboundDocument};
use laracrust_dte::{DigitalCertificate, DteConfig, Rut};
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, FakeResponse, HttpFake};

use crate::common;

pub const TOKEN: &str = "SECRET-TOKEN";
pub const AGENT: &str = "Laracrust-Dte/0.1 (Rust; PROG 1.0)";
pub const SEED: &str = "030530912198";

/// Answers every RUT with the fixture certificate.
struct FixtureCertificate;

#[async_trait]
impl CertificateResolver for FixtureCertificate {
    async fn certificate(&self, _rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        Ok(Some(certificate()))
    }
}

/// Has no certificate for anyone.
struct NoCertificate;

#[async_trait]
impl CertificateResolver for NoCertificate {
    async fn certificate(&self, _rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        Ok(None)
    }
}

pub fn certificate() -> DigitalCertificate {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/static/user_password_is_password.pfx"
    );

    DigitalCertificate::from_pkcs12(&std::fs::read(path).unwrap(), "password").unwrap()
}

fn configure(environment: Option<&'static str>) -> ApplicationBuilder {
    common::configure()
        .refresh_database()
        .with_config(move |config, _| {
            config.section_mut::<DteConfig>().environment = environment.map(str::to_owned);
        })
        .with_services(|app| {
            app.singleton_as(async |_app| {
                Ok(Arc::new(FixtureCertificate) as Arc<dyn CertificateResolver>)
            });
        })
}

pub fn production() -> Application {
    configure(Some("production")).create()
}

pub fn certification() -> Application {
    configure(Some("certification")).create()
}

/// The application environment of tests, where SII is never contacted.
pub fn testing() -> Application {
    configure(None).create()
}

pub fn without_certificate() -> Application {
    configure(Some("production"))
        .with_services(|app| {
            app.singleton_as(async |_app| {
                Ok(Arc::new(NoCertificate) as Arc<dyn CertificateResolver>)
            });
        })
        .create()
}

pub fn long_ttl() -> Application {
    configure(Some("production"))
        .with_config(|config, _| config.section_mut::<DteConfig>().soap.token_ttl = 7200)
        .create()
}

pub fn prefixed() -> Application {
    configure(Some("production"))
        .with_config(|config, _| config.section_mut::<DteConfig>().cache.prefix = "erp".to_owned())
        .create()
}

pub fn issuer() -> Rut {
    common::rut("76.123.456-0")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The SOAP answer of a `.jws` operation, its result escaped as SII sends it.
pub fn soap(operation: &str, result: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><soapenv:Envelope \
         xmlns:soapenv=\"http://schemas.xmlsoap.org/soap/envelope/\"><soapenv:Body>\
         <ns1:{operation}Response xmlns:ns1=\"http://DefaultNamespace\"><{operation}Return>{}\
         </{operation}Return></ns1:{operation}Response></soapenv:Body></soapenv:Envelope>",
        escape(result)
    )
}

/// An authentication answer with a state and, inside the body, an element.
pub fn answer(state: &str, element: &str, value: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><SII:RESPUESTA \
         xmlns:SII=\"http://www.sii.cl/XMLSchema\"><SII:RESP_HDR><SII:ESTADO>{state}</SII:ESTADO>\
         </SII:RESP_HDR><SII:RESP_BODY><{element}>{value}</{element}></SII:RESP_BODY>\
         </SII:RESPUESTA>"
    )
}

pub fn seed(state: &str) -> FakeResponse {
    client::response().body(soap("getSeed", &answer(state, "SEMILLA", SEED)))
}

pub fn token(state: &str, value: &str) -> FakeResponse {
    client::response().body(soap("getToken", &answer(state, "TOKEN", value)))
}

/// A fake that hands out `TOKEN` over SOAP.
pub fn authenticating() -> HttpFake {
    client::fake()
        .with("*CrSeed.jws", seed("00"))
        .with("*GetTokenFromSeed.jws", token("00", TOKEN))
}

/// A envelope of `issuer`, sent by another person.
pub async fn envelope() -> laravel::Result<SiiDteEnvelope> {
    let mut envelope = SiiDteEnvelope::factory().create().await?;
    envelope.issuer = issuer();
    envelope.sender = common::rut("12.345.678-5");

    Ok(envelope)
}

/// A invoice of `issuer`, with folio 501.
pub async fn dte() -> laravel::Result<SiiDte> {
    let mut dte = SiiDte::factory().create().await?;
    dte.issuer = issuer();
    dte.receiver = common::rut("12.345.678-5");
    dte.document_type = 33;
    dte.folio = Some(501);
    dte.issued_on = Some("2026-08-06".parse()?);
    dte.amount_total = 119_000;

    Ok(dte)
}

/// A book of `issuer`, uploaded as 123456.
pub async fn book() -> laravel::Result<SiiIecv> {
    let mut book = SiiIecv::factory().create().await?;
    book.issuer = issuer();
    book.track_id = Some("123456".to_owned());

    Ok(book)
}

/// A invoice, folio 17, that `issuer` sent us.
pub async fn inbound_document() -> laravel::Result<SiiInboundDocument> {
    let mut document = SiiInboundDocument::factory().create().await?;
    document.issuer = issuer();
    document.receiver = common::rut("12.345.678-5");
    document.folio = 17;

    Ok(document)
}
