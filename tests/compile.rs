//! The compile function behind `build`, `dte:compile` and the queued job.

mod common;
#[path = "common/documents.rs"]
mod documents;

use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::events::{
    DteBuilding, DteBuilt, DteCompiled, DteCompiling, DteCreated, DteCreating, DteFailed,
};
use laracrust_dte::jobs::CompileDte;
use laracrust_dte::models::{SiiCaf, SiiDte};
use laracrust_dte::{DteError, DteStatus, Item, ReceiverData, Rut, lifecycle};
use laravel::prelude::*;
use laravel::storage;
use laravel::testing::prelude::*;
use laravel::{db, event, queue};

fn builder() -> InvoiceBuilder {
    InvoiceBuilder::new()
        .received_by(
            ReceiverData::new(Rut::from_num(77_777_777), "Cliente")
                .activity("Food")
                .address("Main 1")
                .commune("Santiago"),
        )
        .add_item(Item::new("Bread", 1_000))
}

async fn stored(id: i64) -> laravel::Result<SiiDte> {
    SiiDte::find_or_fail(id).await
}

/// A pending invoice nobody compiled yet.
async fn pending() -> laravel::Result<SiiDte> {
    let queue = queue::fake();
    let dte = builder().build().await?;

    queue.assert_pushed::<CompileDte>();

    stored(dte.id).await
}

#[laravel::test(app = documents::app)]
async fn build_queues_the_compilation_and_the_job_does_it(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let events = event::fake();
    let dte = pending().await?;

    assert_eq!(dte.status, DteStatus::Pending);
    assert_eq!(dte.folio, None);
    events.assert_dispatched::<DteCreating>();
    events.assert_dispatched::<DteCreated>();

    CompileDte { dte_id: dte.id }.dispatch_sync().await?;

    assert_eq!(stored(dte.id).await?.status, DteStatus::Outbox);
    events.assert_dispatched::<DteCompiling>();
    events.assert_dispatched::<DteBuilding>();
    events.assert_dispatched::<DteBuilt>();
    events.assert_dispatched::<DteCompiled>();

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn the_command_compiles_a_pending_document_once(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let dte = pending().await?;

    app.command(&format!("dte:compile {}", dte.id))
        .await
        .assert_successful();
    assert_eq!(stored(dte.id).await?.folio, Some(1));

    app.command(&format!("dte:compile {}", dte.id))
        .await
        .assert_failed();
    let error = lifecycle::compile(stored(dte.id).await?).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::NotCompilable)
    );
    assert_eq!(stored(dte.id).await?.status, DteStatus::Outbox);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_claimed_document_is_not_compiled_twice(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let stale = pending().await?;

    CompileDte { dte_id: stale.id }.dispatch_sync().await?;

    // The stale copy still says pending, but the row no longer does.
    let error = lifecycle::compile(stale.clone()).await.unwrap_err();

    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::AlreadyProcessing)
    );
    assert_eq!(stored(stale.id).await?.status, DteStatus::Outbox);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_failure_returns_to_draft_with_the_reason_and_keeps_the_folio(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    storage::fake("local")?;
    let events = event::fake();

    assert!(builder().build_sync().await.is_err());

    let dte = SiiDte::query().first_or_fail().await?;
    let failure = &dte.failure.as_ref().expect("a failure").0;

    assert_eq!(dte.status, DteStatus::Draft);
    assert_eq!(dte.folio, Some(1), "nobody saw the folio, so it is kept");
    assert_eq!(failure.stage, "compile");
    assert_eq!(failure.exception.as_deref(), Some("Certificate"));
    assert!(failure.error.contains("No digital certificate"));
    events.assert_dispatched::<DteFailed>();

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn without_folios_the_document_waits_for_a_caf(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    db::table("sii_cafs").delete().await?;

    let dte = builder().build_sync().await?;

    assert_eq!(dte.status, DteStatus::RequiresCaf);
    assert_eq!(stored(dte.id).await?.status, DteStatus::RequiresCaf);
    assert_eq!(SiiCaf::query().count().await?, 0);

    Ok(())
}

fn strict_app() -> Application {
    common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<laracrust_dte::DteConfig>();
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(laracrust_dte::CompanyData::new(documents::golden_issuer()));
            dte.validation.xsd_enabled = true;
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = strict_app)]
async fn the_schema_is_checked_when_enabled(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    assert_eq!(builder().build_sync().await?.status, DteStatus::Outbox);
    let receipt = laracrust_dte::builders::ReceiptBuilder::new()
        .add_item(Item::new("Bread", 1_190))
        .build_sync()
        .await?;
    assert_eq!(receipt.status, DteStatus::Outbox);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_run_that_lost_the_claim_leaves_the_winner_alone(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let stale = pending().await?;
    let mut winner = stored(stale.id).await?;
    winner.transition_to(DteStatus::Building).await?;

    let error = lifecycle::compile(stale.clone()).await.unwrap_err();

    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::AlreadyProcessing)
    );
    let kept = stored(stale.id).await?;
    assert_eq!(kept.status, DteStatus::Building);
    assert!(kept.failure.is_none());

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_building_document_is_not_claimed_again(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut dte = pending().await?;
    dte.transition_to(DteStatus::Building).await?;

    let error = lifecycle::compile(stored(dte.id).await?).await.unwrap_err();

    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::AlreadyProcessing)
    );
    assert_eq!(stored(dte.id).await?.folio, None);

    // A build that crashed is reclaimed to draft after 30 minutes and can be built again.
    app.travel(laravel::time::SignedDuration::from_mins(31));
    laracrust_dte::envelopes::reclaim_stale().await?;
    let mut draft = stored(dte.id).await?;
    assert_eq!(draft.status, DteStatus::Draft);
    draft.transition_to(DteStatus::Pending).await?;
    assert_eq!(lifecycle::compile(draft).await?.status, DteStatus::Outbox);

    Ok(())
}
