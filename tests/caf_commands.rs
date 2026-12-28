//! `dte:check-cafs`, `dte:make-fake-caf` and `dte:make-fake-cert`.

mod common;

use laracrust_dte::caf::CafData;
use laracrust_dte::commands::make_fake_caf::fake_caf;
use laracrust_dte::events::{CafExpiring, CafNearDepleted};
use laracrust_dte::models::SiiCaf;
use laracrust_dte::{DigitalCertificate, DteConfig, DteType, Rut};
use laravel::event;
use laravel::model::create;
use laravel::prelude::*;
use laravel::storage;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::time::civil::Date;

fn app() -> Application {
    common::configure().refresh_database().create()
}

fn company_app() -> Application {
    common::configure()
        .refresh_database()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().company =
                Some(laracrust_dte::CompanyData::new(common::issuer()));
        })
        .create()
}

fn production_app() -> Application {
    common::configure()
        .refresh_database()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().environment = Some("production".to_owned());
        })
        .create()
}

async fn caf(current: u32, expires_in: i64) -> laravel::Result<SiiCaf> {
    create!(SiiCaf::factory() {
        folio_from: 1_u32,
        folio_to: 100_u32,
        folio_current: current,
        expires_on: Some(laravel::time::today().saturating_add(expires_in.days())),
    })
    .await
}

#[laravel::test(app = app)]
async fn a_healthy_caf_raises_nothing(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    caf(80, 10).await?;

    app.command("dte:check-cafs --threshold 10")
        .await
        .assert_successful()
        .assert_error_output_contains("CAF depletion and expiration check completed.");

    events.assert_not_dispatched::<CafNearDepleted>();
    events.assert_not_dispatched::<CafExpiring>();

    Ok(())
}

#[laravel::test(app = app)]
async fn a_caf_near_depletion_is_reported_with_what_is_left(
    app: Application,
) -> laravel::Result<()> {
    let events = event::fake();
    let near = caf(92, 10).await?;
    let mut annulled = caf(92, 10).await?;
    annulled.annul_folios(&[(93, 100).into()], "").await?;

    // The configured threshold is 10 percent.
    app.command("dte:check-cafs").await.assert_successful();

    events.assert_dispatched_where::<CafNearDepleted>(|event| {
        event.caf.id == near.id && event.remaining_folios == 9 && event.percentage_remaining == 9.0
    });
    events.assert_dispatched_where::<CafNearDepleted>(|event| {
        event.caf.id == annulled.id && event.remaining_folios == 1
    });
    events.assert_not_dispatched::<CafExpiring>();

    Ok(())
}

#[laravel::test(app = app)]
async fn a_caf_expiring_within_a_week_is_reported(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let expiring = caf(80, 5).await?;
    caf(80, 30).await?;

    app.command("dte:check-cafs").await.assert_successful();

    events.assert_dispatched_times::<CafExpiring>(1);
    events.assert_dispatched_where::<CafExpiring>(|event| {
        // Santiago may still be on the day before UTC's.
        event.caf.id == expiring.id && (5..=6).contains(&event.days_left)
    });
    events.assert_not_dispatched::<CafNearDepleted>();

    Ok(())
}

#[test]
fn the_fake_caf_equals_the_golden_file() {
    let key = laracrust_dte::xml::private_key_from_pem(include_str!("fixtures/static/caf33.key"))
        .unwrap();
    let date: Date = "2020-09-27".parse().unwrap();
    let xml = fake_caf(
        &Rut::from_num(11_111_111),
        DteType::InvoiceExempt,
        1,
        100,
        date,
        &key,
    )
    .unwrap();

    assert_eq!(xml, include_str!("fixtures/caf/caf34.xml"));
}

#[laravel::test(app = app)]
async fn the_fake_caf_goes_to_a_file_the_parser_accepts(app: Application) -> laravel::Result<()> {
    let path = format!("{}/fake-caf.xml", env!("CARGO_TARGET_TMPDIR"));

    app.command(&format!(
        "dte:make-fake-caf --rut 76.123.456-0 --from 100 --to 200 --file {path}"
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("(Type: 33, Folios: 100-200)...")
    .assert_error_output_contains("Successfully created fake CAF at:");

    let data = CafData::parse(&std::fs::read_to_string(path)?)?;
    assert_eq!(data.issuer, Rut::from_num(76_123_456));
    assert_eq!((data.folio_from, data.folio_to), (100, 200));

    Ok(())
}

#[laravel::test(app = app)]
async fn the_fake_caf_can_be_inserted(app: Application) -> laravel::Result<()> {
    app.command("dte:make-fake-caf --rut 76.123.456-0 --type 39 --from 5 --to 9 --db")
        .await
        .assert_successful()
        .assert_error_output_contains("Successfully inserted fake CAF into the database.");

    let caf = SiiCaf::query().first_or_fail().await?;
    assert_eq!(caf.issuer, Rut::from_num(76_123_456));
    assert_eq!(
        (caf.document_type, caf.folio_current, caf.folio_to),
        (39, 5, 9)
    );
    assert_eq!(
        caf.expires_on,
        Some(caf.authorized_on.saturating_add(6.months()))
    );
    CafData::parse(&caf.xml.0)?;

    Ok(())
}

#[laravel::test(app = company_app)]
async fn the_fake_caf_is_printed_for_the_company_by_default(
    app: Application,
) -> laravel::Result<()> {
    app.command("dte:make-fake-caf")
        .await
        .assert_successful()
        .assert_output_contains("<RE>76123456-0</RE>")
        .assert_output_contains("<TD>33</TD>");

    Ok(())
}

#[laravel::test(app = app)]
async fn the_fake_caf_refuses_bad_input(app: Application) -> laravel::Result<()> {
    app.command("dte:make-fake-caf --type invalid")
        .await
        .assert_failed()
        .assert_error_output_contains("Invalid DTE type provided: invalid.");
    app.command("dte:make-fake-caf --from 9 --to 1")
        .await
        .assert_failed();
    app.command("dte:make-fake-caf --file /does/not/exist/caf.xml")
        .await
        .assert_failed()
        .assert_error_output_contains("Failed to write CAF to /does/not/exist/caf.xml.");

    Ok(())
}

#[laravel::test(app = production_app)]
async fn fake_assets_are_never_made_in_production(app: Application) -> laravel::Result<()> {
    let disk = storage::fake("local")?;

    app.command("dte:make-fake-caf --db")
        .await
        .assert_failed()
        .assert_error_output_contains("cannot be made in production");
    app.command("dte:make-fake-cert")
        .await
        .assert_failed()
        .assert_error_output_contains("cannot be made in production");

    assert!(!disk.exists("dte/certificate.p12").await?);
    assert_eq!(SiiCaf::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = company_app)]
async fn the_fake_certificate_opens_and_names_the_company(app: Application) -> laravel::Result<()> {
    let disk = storage::fake("local")?;

    app.command("dte:make-fake-cert --disk local --path certificate.p12 --password test-pass")
        .await
        .assert_successful()
        .assert_error_output_contains("Generating dummy certificate for")
        .assert_error_output_contains(
            "Successfully created fake certificate at disk local: certificate.p12",
        )
        .assert_error_output_contains("Password: test-pass");

    let pkcs12 = disk.get("certificate.p12").await?;
    let certificate = DigitalCertificate::from_pkcs12(&pkcs12, "test-pass")?;
    let now = laravel::now().timestamp();
    assert!(certificate.is_valid_at(now));
    assert!(certificate.valid_to().as_second() - now.as_second() > 3 * 364 * 86_400);

    let der = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        certificate.certificate_base64(),
    )
    .unwrap();
    for part in [
        "Test Corp",
        "76123456-0",
        "LARAVEL DEVELOPMENT FAKE CERTIFICATE",
        "hello@example.com",
    ] {
        assert!(
            der.windows(part.len())
                .any(|bytes| bytes == part.as_bytes()),
            "{part}"
        );
    }

    Ok(())
}
