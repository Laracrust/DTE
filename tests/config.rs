//! Configuration defaults, environment variables and the default resolvers.

mod common;

use laracrust_dte::config::endpoints;
use laracrust_dte::{
    DteConfig, DteEnvironment, DteError, IssuerResolver, SenderResolver, TenantResolver,
};
use laravel::Application;
use laravel::config::Env;
use laravel::config::app::Environment;

fn config_from(pairs: &[(&str, &str)]) -> DteConfig {
    DteConfig::from_env(&Env::from_iter(pairs.iter().copied()))
}

#[test]
fn defaults_match_the_php_configuration() {
    let config = config_from(&[]);

    assert_eq!(config.environment, None);
    assert_eq!(config.taxes.iva_rate, 19);
    assert!(!config.validation.xsd_enabled);
    assert_eq!(config.certificate.disk, "local");
    assert_eq!(config.certificate.path, "dte/certificate.p12");
    assert_eq!(config.certificate.password, None);
    assert_eq!(config.envelopes.max.documents, 20);
    assert_eq!(config.envelopes.max.receipts, 50);
    assert_eq!(config.envelopes.backoff_seconds, 60);
    assert_eq!(config.envelopes.max_holding_minutes, 30);
    assert_eq!(config.envelopes.max_retries, 3);
    assert_eq!(config.envelopes.max_backoff, 900);
    assert_eq!(config.polling.delay_under_30kb, 0);
    assert_eq!(config.cache.store, None);
    assert_eq!(config.cache.prefix, "dte");
    assert_eq!(config.soap.token_ttl, 3600);
    assert_eq!(config.queue.dte.name.as_deref(), Some("default"));
    assert_eq!(config.queue.envelope.name, None);
    assert_eq!(config.caf.depletion_threshold, 10);
    assert_eq!(config.pdf.driver, "dompdf");
    assert_eq!(config.pdf.prefix, "dte/pdf");
    assert_eq!(config.pdf.views["39"], "dte::pdf.document");
    assert!(config.dim.addresses.cache);
    assert_eq!(config.dim.addresses.days, 30);
    assert!(config.dim.auto_email_receipts);
    assert!(config.dim.auto_send_interchange);
    assert!(config.dim.disallowed_prefixes.starts_with("admin,"));
    assert!(config.dim.disallowed_domains.contains("gmail.com"));
    assert_eq!(config.mailbox.default, "imap");
    assert_eq!(config.mailbox.batch_size, 50);
    assert_eq!(config.mailbox.drivers.imap.port, 993);
    assert_eq!(config.mailbox.drivers.imap.encryption, "ssl");
    assert_eq!(config.mailbox.drivers.aws_ses.region, "us-east-1");
    assert!(config.company.is_none());
}

#[test]
fn environment_variables_override_the_defaults() {
    let config = config_from(&[
        ("DTE_ENV", "certification"),
        ("DTE_IVA_RATE", "20"),
        ("DTE_MAX_DOCUMENTS_RECEIPTS", "10"),
        ("DTE_QUEUE_DTE", "documents"),
        ("DTE_QUEUE_TRACK_CONNECTION", "redis"),
        ("DTE_IMAP_HOST", "mail.example.com"),
        ("GOOGLE_REFRESH_TOKEN", "token"),
        ("DTE_EXCHANGE_CACHE_DIM", "false"),
    ]);

    assert_eq!(config.environment.as_deref(), Some("certification"));
    assert_eq!(config.taxes.iva_rate, 20);
    assert!(!config.dim.addresses.cache);
    assert_eq!(config.envelopes.max.receipts, 10);
    assert_eq!(config.queue.dte.name.as_deref(), Some("documents"));
    assert_eq!(config.queue.track.connection.as_deref(), Some("redis"));
    assert_eq!(
        config.mailbox.drivers.imap.host.as_deref(),
        Some("mail.example.com")
    );
    assert_eq!(
        config.mailbox.drivers.google.refresh_token.as_deref(),
        Some("token")
    );
}

#[test]
fn the_iva_rate_must_be_a_percentage() {
    let mut config = config_from(&[]);

    assert_eq!(config.iva_decimal(), Ok(0.19));

    config.taxes.iva_rate = 0;
    assert_eq!(config.iva_rate(), Err(DteError::InvalidIvaRate { rate: 0 }));
}

#[test]
fn the_fake_certificate_password_never_applies_in_production() {
    let config = config_from(&[]);

    assert_eq!(
        config.certificate_password(DteEnvironment::Local),
        Ok("secret")
    );
    assert_eq!(
        config.certificate_password(DteEnvironment::Production),
        Err(DteError::MissingCertificatePassword)
    );
}

#[test]
fn secrets_stay_out_of_debug_output() {
    let mut config = config_from(&[
        ("DTE_IMAP_PASSWORD", "hunter2"),
        ("AWS_SECRET_ACCESS_KEY", "hunter2"),
    ]);
    config.certificate.password = Some("hunter2".to_owned());

    assert!(!format!("{config:?}").contains("hunter2"));
}

#[test]
fn the_environment_resolves_with_the_php_fallbacks() {
    let resolve = DteEnvironment::resolve;

    assert_eq!(
        resolve(None, &Environment::Production),
        DteEnvironment::Production
    );
    assert_eq!(
        resolve(None, &Environment::Testing),
        DteEnvironment::Testing
    );
    assert_eq!(resolve(None, &Environment::Staging), DteEnvironment::Local);
    assert_eq!(
        resolve(Some("certification"), &Environment::Production),
        DteEnvironment::Certification
    );
    assert_eq!(
        resolve(Some("other"), &Environment::Production),
        DteEnvironment::Local
    );
    assert_eq!(endpoints::USER_AGENT, "Laracrust-Dte/0.1 (Rust; PROG 1.0)");
}

#[laravel::test(app = common::create_with_company)]
async fn the_default_resolvers_answer_with_the_company(_app: Application) -> laravel::Result<()> {
    let issuers = laravel::resolve::<dyn IssuerResolver>().await?;
    let senders = laravel::resolve::<dyn SenderResolver>().await?;
    let tenants = laravel::resolve::<dyn TenantResolver>().await?;
    let rut = common::rut("76.123.456-0");

    assert_eq!(issuers.issuer(None).await?, Some(common::issuer()));
    assert_eq!(
        senders.sender(rut.clone()).await?,
        Some(common::rut("12.345.678-5"))
    );
    assert!(tenants.tenant(rut).await?.is_none());

    Ok(())
}

#[laravel::test(app = common::create)]
async fn without_a_company_there_is_no_issuer(_app: Application) -> laravel::Result<()> {
    let issuers = laravel::resolve::<dyn IssuerResolver>().await?;

    assert_eq!(issuers.issuer(None).await?, None);

    Ok(())
}
