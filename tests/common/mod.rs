//! Shared test application and helpers for the `laracrust-dte` suites.

#![allow(dead_code)] // Each test target uses only some helpers.

use laracrust_dte::{CompanyData, DteConfig, DteServiceProvider, IssuerData, Rut};
use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// `TEST_DATABASE_URL`, which the CI database jobs set, else in-memory SQLite.
pub fn database_url() -> String {
    std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned())
}

/// Returns a test application builder with the package registered, over [`database_url`].
pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("DATABASE_URL", database_url().as_str()),
            ("DB_MAX_CONNECTIONS", "1"),
        ])
        .with_providers(|providers| {
            providers.add(DteServiceProvider);
        })
}

/// Builds the default test application.
pub fn create() -> Application {
    configure().create()
}

/// Builds a test application with a configured company.
pub fn create_with_company() -> Application {
    configure()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().company =
                Some(CompanyData::new(issuer()).sender_rut(Rut::from_num(12_345_678)));
        })
        .create()
}

/// A valid issuer.
pub fn issuer() -> IssuerData {
    IssuerData::new(rut("76.123.456-0"), "Test Corp")
        .activity("Software")
        .activity_code("620200")
        .address("Main St")
        .commune("Santiago")
        .resolution("2024-01-01", 1)
}

/// Parses a RUT written in a test.
pub fn rut(text: &str) -> Rut {
    Rut::parse(text).expect("the test RUT can be read")
}

/// Builds a test application whose certificate password is the one of the fixture.
pub fn create_with_certificate_password() -> Application {
    configure()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().certificate.password = Some("password".to_owned());
        })
        .create()
}
