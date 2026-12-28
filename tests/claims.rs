//! Acceptance, claims and the phantom invoice command.

mod common;
#[path = "common/interchange.rs"]
mod interchange;

use interchange::{certification, received, sii};
use laracrust_dte::events::{InboundDteAcknowledged, InboundDteAnswered};
use laracrust_dte::models::SiiInboundDocument;
use laracrust_dte::xml::{XmlDocument, verify};
use laracrust_dte::{InboundDteStatus, RespuestaDteMail};
use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::SignedDuration;
use laravel::{event, mail};

const CLAIMS: &str = "registroreclamodte";

fn sent_actions(http: &laravel::http::client::HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.url().contains(CLAIMS))
        .map(|request| {
            let body = String::from_utf8_lossy(request.body()).into_owned();
            let action = body.split("<accionDoc>").nth(1).unwrap_or_default();

            action.split('<').next().unwrap_or_default().to_owned()
        })
        .collect()
}

fn certificate() -> laravel::Result<laracrust_dte::DigitalCertificate> {
    Ok(laracrust_dte::testing::fake_digital_certificate(
        &common::rut("76123456-0"),
    )?)
}

/// What SII's receipt schema says about `xml`. The package does not ship that schema.
fn schema_errors(xml: &str) -> laravel::Result<Vec<String>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = std::env::temp_dir().join(format!("dte-receipts-{}", std::process::id()));
    std::fs::create_dir_all(&directory)?;
    let utf8 = |text: String| text.replace("ISO-8859-1", "UTF-8");

    for file in [
        "tests/fixtures/EnvioRecibos_v10.xsd",
        "tests/fixtures/Recibos_v10.xsd",
        "resources/xsd/SiiTypes_v10.xsd",
        "resources/xsd/xmldsignature_v10.xsd",
    ] {
        let source = root.join(file);
        let text = String::from_utf8(std::fs::read(&source)?)
            .unwrap_or_else(|error| laracrust_dte::encoding::from_latin1(error.as_bytes()));
        std::fs::write(
            directory.join(source.file_name().unwrap_or_default()),
            utf8(text),
        )?;
    }

    let main = directory.join("EnvioRecibos_v10.xsd");
    let text = std::fs::read_to_string(&main)?;
    let parsed = uppsala::parse(&text).expect("the schema parses");
    let validator = uppsala::XsdValidator::from_schema_with_base_path(&parsed, Some(&main))
        .expect("the schema compiles");
    let document = utf8(xml.to_owned());
    let document = uppsala::parse(&document).expect("the receipt parses");
    let errors = validator.validate(&document);
    std::fs::remove_dir_all(&directory)?;

    Ok(errors.into_iter().map(|error| error.message).collect())
}

async fn stored(id: i64) -> laravel::Result<SiiInboundDocument> {
    SiiInboundDocument::find_or_fail(id).await
}

#[laravel::test(app = certification)]
async fn accepting_signs_and_mails_the_receipt_once(_app: Application) -> laravel::Result<()> {
    let http = sii("", 0).await?;
    let mails = mail::fake();
    let mut document = received(InboundDteStatus::Received).await?;
    let mut copy = document.clone();
    let signer = common::rut("11111111-1");

    let xml = document
        .accept(&signer, "Bodega \u{d1}u\u{f1}oa", &certificate()?, None)
        .await?;

    let parsed = XmlDocument::parse(&xml)?;
    assert_eq!(schema_errors(&xml)?, Vec::<String>::new());
    verify(&parsed, Some("Recibo-33-1")).map_err(laracrust_dte::DteError::from)?;
    verify(&parsed, Some("SetRecibos-1")).map_err(laracrust_dte::DteError::from)?;
    let saved = stored(document.id).await?;
    assert_eq!(saved.status, InboundDteStatus::CommercialAccepted);
    assert_eq!(saved.claim_status.as_deref(), Some("ACD"));
    mails.assert_queued_to::<RespuestaDteMail>("dte@vendor.cl");

    // A copy read before the answer is refused by the row, without asking SII.
    assert!(copy.reject().await.is_err());
    assert!(document.reject().await.is_err());
    assert_eq!(sent_actions(&http), ["ACD"]);

    Ok(())
}

#[laravel::test(app = certification)]
async fn sii_gets_its_own_codes_and_the_row_keeps_those_of_php(
    _app: Application,
) -> laravel::Result<()> {
    let http = sii("", 0).await?;
    let events = event::fake();
    let mut document = received(InboundDteStatus::PhantomPending).await?;

    document.confirm_goods_receipt().await?;
    assert_eq!(
        stored(document.id).await?.claim_status.as_deref(),
        Some("RMA")
    );
    document.reject_goods().await?;
    let saved = stored(document.id).await?;

    assert_eq!(saved.status, InboundDteStatus::CommercialRejected);
    assert_eq!(saved.claim_status.as_deref(), Some("ERM"));
    assert_eq!(sent_actions(&http), ["ERM", "RFT"]);
    events.assert_dispatched_times::<InboundDteAnswered>(2);
    events.assert_not_dispatched::<InboundDteAcknowledged>();

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_refused_call_releases_the_document(_app: Application) -> laravel::Result<()> {
    let _http = sii("", 7).await?;
    let mut document = received(InboundDteStatus::Received).await?;

    assert!(document.reject_partial().await.is_err());

    let saved = stored(document.id).await?;
    assert_eq!(saved.status, InboundDteStatus::Received);
    assert_eq!(saved.claim_status, None);

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_call_in_flight_blocks_another_until_it_is_stale(
    app: Application,
) -> laravel::Result<()> {
    let http = sii("", 0).await?;
    let mut document = received(InboundDteStatus::Received).await?;
    update!(document {
        claim_status: Some("sending".to_owned())
    })
    .await?;

    assert!(document.reject().await.is_err());
    assert!(sent_actions(&http).is_empty());

    app.travel_to(laravel::now().timestamp() + SignedDuration::from_secs(3600));
    document.reject().await?;
    assert_eq!(sent_actions(&http), ["RCD"]);

    Ok(())
}

#[laravel::test(app = certification)]
async fn phantoms_are_rejected_inside_the_legal_window(app: Application) -> laravel::Result<()> {
    let http = sii("", 0).await?;
    app.command("dte:reject-phantom-invoices")
        .await
        .assert_successful()
        .assert_error_output_contains("No expiring phantom invoices found.");

    let days = |days: i64| laravel::now().timestamp() - SignedDuration::from_secs(days * 86_400);
    let mut recent = received(InboundDteStatus::PhantomPending).await?;
    update!(recent {
        received_at: Some(days(7))
    })
    .await?;

    app.command("dte:reject-phantom-invoices --days=8")
        .await
        .assert_error_output_contains("No expiring phantom invoices found.");
    app.command("dte:reject-phantom-invoices")
        .await
        .assert_error_output_contains("Rejected 1 phantom invoices. Failed: 0.");
    assert_eq!(sent_actions(&http), ["RCD"]);

    let mut recent = stored(recent.id).await?;
    update!(recent {
        status: InboundDteStatus::PhantomPending,
        claim_status: None::<String>,
        received_at: Some(days(9)),
    })
    .await?;
    app.command("dte:reject-phantom-invoices")
        .await
        .assert_error_output_contains("Rejected 0 phantom invoices. Failed: 0.");

    Ok(())
}

struct Directory;

#[async_trait::async_trait]
impl laracrust_dte::ExchangeDirectory for Directory {
    async fn exchange_email(&self, _rut: &laracrust_dte::Rut) -> laravel::Result<Option<String>> {
        Ok(Some("registered@vendor.cl".to_owned()))
    }
}

struct DirectoryProvider;

impl laravel::foundation::ServiceProvider for DirectoryProvider {
    fn register(&self, app: &mut laravel::container::Registrar) {
        app.singleton_as(async |_app| {
            Ok(std::sync::Arc::new(Directory)
                as std::sync::Arc<dyn laracrust_dte::ExchangeDirectory>)
        });
    }
}

fn directory() -> Application {
    common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<laracrust_dte::DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
        })
        .with_providers(|providers| {
            providers.add(DirectoryProvider);
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = directory)]
async fn the_receipt_goes_to_the_registered_address(_app: Application) -> laravel::Result<()> {
    let _http = sii("", 0).await?;
    let mails = mail::fake();
    let mut document = received(InboundDteStatus::Received).await?;

    document
        .accept(&common::rut("11111111-1"), "here", &certificate()?, None)
        .await?;

    mails.assert_queued_to::<RespuestaDteMail>("registered@vendor.cl");

    Ok(())
}
