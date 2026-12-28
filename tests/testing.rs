//! The testing helpers, with the scenarios of the PHP README.

mod common;

use laracrust_dte::builders::{InvoiceBuilder, ReceiptBuilder};
use laracrust_dte::contracts::{CertificateResolver, IssuerResolver};
use laracrust_dte::events::DteRejected;
use laracrust_dte::jobs::{CompileDte, PollEnvelope};
use laracrust_dte::models::{SiiCaf, SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload};
use laracrust_dte::testing::{self, DteFake};
use laracrust_dte::{DteConfig, DteStatus, DteType, EnvelopeStatus, Item, ReceiverData, Rut};
use laravel::http::client;
use laravel::model;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::{event, storage};

fn database() -> Application {
    common::configure().refresh_database().create()
}

fn certification() -> Application {
    common::configure()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().environment = Some("certification".to_owned());
        })
        .refresh_database()
        .create()
}

fn invoice() -> InvoiceBuilder {
    InvoiceBuilder::new()
        .received_by(
            ReceiverData::new(Rut::from_num(77_777_777), "Customer")
                .activity("Retail")
                .address("Main 1")
                .commune("Santiago"),
        )
        .add_item(Item::new("Consulting", 50_000).quantity(2.0))
}

#[laravel::test(app = database)]
async fn a_new_fake_has_recorded_nothing(app: Application) {
    let fake = DteFake::install(&app);

    fake.assert_not_created();
    assert!(fake.last_created().is_none());
    assert!(fake.documents().is_empty());
}

#[laravel::test(app = database)]
async fn created_documents_are_recorded_in_order(app: Application) -> laravel::Result<()> {
    testing::fake_company(&app);
    let fake = DteFake::install(&app);

    let first = invoice().build().await?;
    let second = ReceiptBuilder::new()
        .add_item(Item::new("Bread", 1_190))
        .draft()
        .await?;

    assert_eq!(first.status, DteStatus::Pending);
    assert_eq!(second.status, DteStatus::Draft);
    fake.assert_created();
    fake.assert_created_times(2);
    fake.assert_created_for(DteType::Invoice);
    fake.assert_created_for_times(DteType::Receipt, 1);
    assert_eq!(fake.created_for(DteType::Invoice)[0].id, first.id);
    assert_eq!(fake.last_created().map(|dte| dte.id), Some(second.id));
    assert_eq!(fake.created()[0].amount_net, 100_000);

    let documents = fake.documents();
    assert_eq!(documents[0].blocks.detail_items.items[0].name, "Consulting");

    // `build` queued the compilation, and the fake kept it from running.
    fake.queue().assert_pushed_times::<CompileDte>(1);
    assert_eq!(SiiDte::find_or_fail(first.id).await?.folio, None);

    fake.flush();
    fake.assert_not_created();

    Ok(())
}

#[laravel::test(app = database)]
async fn a_rebuilt_document_compiles_with_the_fake_caf_and_certificate(
    app: Application,
) -> laravel::Result<()> {
    let company = testing::fake_company(&app);
    testing::fake_certificates(&app, None);
    testing::create_fake_caf(&app, &company.issuer.rut, DteType::Invoice).await;
    assert_eq!(SiiCaf::query().count().await?, 1);
    let fake = DteFake::install(&app);

    let draft = invoice().draft().await?;
    let compiled = InvoiceBuilder::hydrate(&draft).await?.build_sync().await?;

    assert_eq!(compiled.id, draft.id);
    assert_eq!(compiled.status, DteStatus::Outbox);
    assert_eq!(compiled.folio, Some(1));
    fake.assert_created_times(2);
    assert!(fake.documents()[1].existing.is_some());

    Ok(())
}

#[laravel::test(app = database)]
#[should_panic(expected = "No documents were created.")]
async fn asserting_a_creation_fails_without_documents(app: Application) {
    DteFake::install(&app).assert_created();
}

#[laravel::test(app = database)]
#[should_panic(expected = "Expected 3 documents to be created, but 0 were created.")]
async fn a_wrong_count_fails(app: Application) {
    DteFake::install(&app).assert_created_times(3);
}

#[laravel::test(app = database)]
#[should_panic(expected = "No documents of type 39 were created.")]
async fn a_missing_type_fails(app: Application) {
    DteFake::install(&app).assert_created_for(DteType::Receipt);
}

#[laravel::test(app = database)]
#[should_panic(expected = "Expected 3 documents of type 33 to be created, but 0 were created.")]
async fn a_wrong_count_of_a_type_fails(app: Application) {
    DteFake::install(&app).assert_created_for_times(DteType::Invoice, 3);
}

#[laravel::test(app = common::create)]
async fn the_fake_company_issues_and_sends(app: Application) -> laravel::Result<()> {
    let company = testing::fake_company(&app);

    let issuer = app
        .resolve::<dyn IssuerResolver>()
        .await
        .issuer(None)
        .await?;

    assert_eq!(issuer, Some(company.issuer.clone()));
    assert_eq!(company.sender_rut, company.issuer.rut);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn fake_certificates_are_reused_and_limited_to_a_rut(
    app: Application,
) -> laravel::Result<()> {
    let mine = common::rut("11.111.111-1");
    testing::fake_certificates(&app, Some(mine.clone()));
    let resolver = app.resolve::<dyn CertificateResolver>().await;

    let first = resolver.certificate(mine.clone()).await?.expect("one");
    let again = resolver.certificate(mine).await?.expect("one");

    assert_eq!(first.certificate_base64(), again.certificate_base64());
    assert!(first.is_valid_at(laravel::now().timestamp()));
    let other = resolver.certificate(common::rut("99.999.999-9")).await?;
    assert!(other.is_none());

    Ok(())
}

#[laravel::test(app = common::create)]
async fn no_certificates_finds_none(app: Application) -> laravel::Result<()> {
    testing::no_certificates(&app);

    let resolver = app.resolve::<dyn CertificateResolver>().await;

    assert!(
        resolver
            .certificate(Rut::from_num(11_111_111))
            .await?
            .is_none()
    );

    Ok(())
}

#[laravel::test(app = database)]
async fn a_rejection_can_be_faked(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let dte = SiiDte::factory().invoice().create().await?;

    DteRejected { dte }.dispatch().await?;

    events.assert_dispatched::<DteRejected>();

    Ok(())
}

#[laravel::test(app = certification)]
async fn polling_updates_the_envelope_status(app: Application) -> laravel::Result<()> {
    storage::fake("local")?;
    testing::fake_company(&app);
    testing::fake_certificates(&app, None);
    let answer = |operation: &str, body: &str| {
        format!(
            "<?xml version=\"1.0\"?><e xmlns:ns1=\"http://DefaultNamespace\">\
             <ns1:{operation}Response><{operation}Return>\
             &lt;SII:RESPUESTA xmlns:SII=\"http://www.sii.cl/XMLSchema\"&gt;\
             &lt;SII:RESP_BODY&gt;{body}&lt;/SII:RESP_BODY&gt;&lt;/SII:RESPUESTA&gt;\
             </{operation}Return></ns1:{operation}Response></e>"
        )
    };
    let field = |name: &str, value: &str| format!("&lt;{name}&gt;{value}&lt;/{name}&gt;");
    let ok = |name: &str| field("ESTADO", "00") + &field(name, "1");
    let _http = client::fake()
        .with("*CrSeed.jws", answer("getSeed", &ok("SEMILLA")))
        .with("*GetTokenFromSeed.jws", answer("getToken", &ok("TOKEN")))
        .with(
            "*QueryEstUp.jws",
            answer("getEstUp", &field("ESTADO", "EPR")),
        );
    let mut envelope = SiiDteEnvelope::factory().create().await?;
    model::update!(envelope {
        kind: "dte".to_owned(),
        status: EnvelopeStatus::Uploaded,
        track_id: Some("12345".to_owned()),
        poll_at: Some(laravel::now().timestamp()),
    })
    .await?;
    model::create!(SiiDteEnvelopePayload {
        sii_dte_envelope_id: envelope.id,
        xml: "<EnvioDTE/>",
    })
    .await?;

    app.job(PollEnvelope {
        envelope_id: envelope.id,
    })
    .await
    .assert_succeeded();

    let status = SiiDteEnvelope::find_or_fail(envelope.id).await?.status;
    assert_eq!(status, EnvelopeStatus::Accepted);

    Ok(())
}
