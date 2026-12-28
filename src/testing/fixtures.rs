//! A fake company, certificate and CAF.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use laracrust_rut::Rut;
use laravel::Application;
use laravel::testing::MakesConsoleRequests;

use crate::certificate::DigitalCertificate;
use crate::commands::make_fake_cert::fake_certificate;
use crate::contracts::{CertificateResolver, IssuerResolver, SenderResolver};
use crate::data::{CompanyData, IssuerData};
use crate::enums::DteType;
use crate::error::DteError;

/// The password of the fake certificates.
const PASSWORD: &str = "secret";

/// A complete issuer for `rut`, with the data of the PHP testing trait.
#[must_use]
pub fn fake_issuer(rut: Rut) -> IssuerData {
    IssuerData::new(rut, "Test Company")
        .activity("Software services")
        .activity_code("620200")
        .address("Main Street 123")
        .commune("Santiago")
        .resolution("2025-01-01", 80)
}

/// Answers with one company, whatever RUT is asked for.
struct FakeCompany(CompanyData);

#[async_trait]
impl IssuerResolver for FakeCompany {
    async fn issuer(&self, _rut: Option<Rut>) -> laravel::Result<Option<IssuerData>> {
        Ok(Some(self.0.issuer.clone()))
    }
}

#[async_trait]
impl SenderResolver for FakeCompany {
    async fn sender(&self, _issuer: Rut) -> laravel::Result<Option<Rut>> {
        Ok(Some(self.0.sender_rut.clone()))
    }
}

/// Makes `company` the issuer and sender of `app`.
pub fn use_company(app: &Application, company: CompanyData) {
    let company = Arc::new(FakeCompany(company));

    app.swap_as(Arc::clone(&company) as Arc<dyn IssuerResolver>);
    app.swap_as(company as Arc<dyn SenderResolver>);
}

/// Configures a [`fake_issuer`] with a random company RUT, which also sends, and returns it.
pub fn fake_company(app: &Application) -> CompanyData {
    let rut = laracrust_rut::Generator::default()
        .as_companies()
        .make_one();
    let company = CompanyData::new(fake_issuer(rut.clone())).sender_rut(rut);

    use_company(app, company.clone());

    company
}

/// Makes a self-signed certificate for `rut`. Each call makes a new key.
///
/// # Errors
///
/// Returns [`DteError::Certificate`] when it cannot be made.
pub fn fake_digital_certificate(rut: &Rut) -> Result<DigitalCertificate, DteError> {
    let pkcs12 = fake_certificate(rut, "Test Company", "test@example.com", PASSWORD)?;

    DigitalCertificate::from_pkcs12(&pkcs12, PASSWORD)
}

/// Gives fake certificates, one per RUT, made on first use.
struct FakeCertificates {
    only: Option<Rut>,
    made: Mutex<HashMap<String, DigitalCertificate>>,
}

#[async_trait]
impl CertificateResolver for FakeCertificates {
    async fn certificate(&self, rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        if self.only.as_ref().is_some_and(|only| *only != rut) {
            return Ok(None);
        }

        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let key = rut.format_basic();

        if let Some(certificate) = made.get(&key) {
            return Ok(Some(certificate.clone()));
        }

        let certificate = fake_digital_certificate(&rut)?;
        made.insert(key, certificate.clone());

        Ok(Some(certificate))
    }
}

/// Gives `app` a fake certificate for every RUT, or only for `only`.
pub fn fake_certificates(app: &Application, only: Option<Rut>) {
    app.swap_as(Arc::new(FakeCertificates {
        only,
        made: Mutex::default(),
    }) as Arc<dyn CertificateResolver>);
}

/// Finds no certificate for any RUT.
struct NoCertificates;

#[async_trait]
impl CertificateResolver for NoCertificates {
    async fn certificate(&self, _rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        Ok(None)
    }
}

/// Leaves `app` without certificates, to test how it copes.
pub fn no_certificates(app: &Application) {
    app.swap_as(Arc::new(NoCertificates) as Arc<dyn CertificateResolver>);
}

/// Stores a CAF of folios 1 to 100 with a new key, through `dte:make-fake-caf`.
///
/// # Panics
///
/// When the command fails, such as in production.
pub async fn create_fake_caf(app: &Application, rut: &Rut, document_type: DteType) {
    app.command(&format!(
        "dte:make-fake-caf --db --rut {} --type {}",
        rut.format_basic(),
        document_type.code()
    ))
    .await
    .assert_successful();
}
