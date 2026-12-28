//! Grouping the outbox into envelopes, by schedule or by hand.

mod common;
#[path = "common/documents.rs"]
mod documents;

use laracrust_dte::builders::{InvoiceBuilder, ReceiptBuilder};
use laracrust_dte::envelopes::{pack_manual, pack_ready};
use laracrust_dte::jobs::ProcessEnvelope;
use laracrust_dte::models::{SiiDte, SiiDteEnvelope};
use laracrust_dte::{
    CompanyData, DteConfig, DteError, DteStatus, EnvelopeStatus, Item, ReceiverData, Rut,
};
use laravel::model;
use laravel::prelude::*;
use laravel::queue;
use laravel::testing::prelude::*;

fn small() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(CompanyData::new(documents::golden_issuer()));
            dte.envelopes.max.documents = 2;
        })
        .refresh_database()
        .create()
}

fn receiver() -> ReceiverData {
    ReceiverData::new(Rut::from_num(77_777_777), "Cliente")
        .activity("Food")
        .address("Main 1")
        .commune("Santiago")
}

fn invoice() -> InvoiceBuilder {
    InvoiceBuilder::new()
        .received_by(receiver())
        .add_item(Item::new("Bread", 1_000))
}

async fn outbox(count: usize) -> laravel::Result<Vec<SiiDte>> {
    let mut dtes = Vec::new();

    for _ in 0..count {
        dtes.push(invoice().build_sync().await?);
    }

    Ok(dtes)
}

async fn status(id: i64) -> laravel::Result<DteStatus> {
    Ok(SiiDte::find_or_fail(id).await?.status)
}

#[laravel::test(app = small)]
async fn a_full_group_is_packed_and_queued_with_backoff(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    assert!(pack_ready().await?.is_empty());

    let invoices = outbox(3).await?;
    let receipt = ReceiptBuilder::new()
        .add_item(Item::new("Coffee", 500))
        .build_sync()
        .await?;
    let queue = queue::fake();
    let envelopes = pack_ready().await?;

    // The full invoice group goes, the lone receipt waits.
    assert_eq!(envelopes.len(), 2);
    assert!(envelopes.iter().all(|e| e.kind == "dte"));
    assert_eq!(envelopes[0].resolution_number, 0);
    for dte in &invoices {
        assert_eq!(status(dte.id).await?, DteStatus::Packed);
    }
    assert_eq!(status(receipt.id).await?, DteStatus::Outbox);
    queue.assert_pushed_times::<ProcessEnvelope>(2);
    queue.assert_pushed_where::<ProcessEnvelope>(|job| {
        job.delay() == laravel::time::SignedDuration::from_secs(60)
    });

    // Holding long enough packs a group that is not full.
    app.travel(laravel::time::SignedDuration::from_mins(31));
    let envelopes = pack_ready().await?;
    assert_eq!(envelopes.len(), 1);
    assert!(envelopes[0].is_receipt());
    assert_eq!(status(receipt.id).await?, DteStatus::Packed);

    Ok(())
}

#[laravel::test(app = small)]
async fn two_concurrent_packs_never_link_a_document_twice(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let invoices = outbox(2).await?;
    let ids: Vec<i64> = invoices.iter().map(|dte| dte.id).collect();
    let _queue = queue::fake();

    let (first, second) = laravel::task::join!(pack_manual(&ids, false), pack_manual(&ids, false));
    let outcomes = [first, second];
    let made: usize = outcomes.iter().flatten().map(Vec::len).sum();

    assert_eq!(made, 1);
    for error in outcomes.iter().filter_map(|o| o.as_ref().err()) {
        assert!(matches!(
            error.downcast_ref::<DteError>(),
            Some(DteError::PackClaim(_) | DteError::Envelope(_))
        ));
    }
    let linked: Vec<_> = SiiDte::query()
        .get()
        .await?
        .into_iter()
        .map(|dte| dte.sii_dte_envelope_id)
        .collect();
    assert_eq!(linked[0], linked[1]);
    assert_eq!(SiiDteEnvelope::query().count().await?, 1);

    Ok(())
}

#[laravel::test(app = small)]
async fn manual_packing_compiles_chunks_and_uploads(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    assert!(pack_manual(&[], false).await?.is_empty());

    let ready = outbox(1).await?.remove(0);
    let draft = invoice().draft().await?;
    let pending = {
        let _queue = queue::fake();
        invoice().build().await?
    };
    let ids = [ready.id, draft.id, pending.id, ready.id];
    let envelopes = pack_manual(&ids, true).await?;

    assert_eq!(envelopes.len(), 2);
    assert!(
        envelopes
            .iter()
            .all(|e| e.status == EnvelopeStatus::Uploaded)
    );
    for id in [ready.id, draft.id, pending.id] {
        assert_eq!(status(id).await?, DteStatus::Sent);
    }

    let error = pack_manual(&[ready.id], false).await.unwrap_err();
    assert!(error.to_string().contains("in envelope"));
    let error = pack_manual(&[999], false).await.unwrap_err();
    assert!(error.to_string().contains("[999] do not exist"));
    let mut rejected = outbox(1).await?.remove(0);
    model::update!(rejected {
        status: DteStatus::Rejected
    })
    .await?;
    let error = pack_manual(&[rejected.id], false).await.unwrap_err();
    assert!(error.to_string().contains("replicate_for_retry"));

    Ok(())
}

#[laravel::test(app = small)]
async fn the_commands_report_what_they_packed(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let ready = outbox(1).await?.remove(0);

    app.command("dte:pack-ready")
        .await
        .assert_successful()
        .assert_error_output_contains("No signed DTEs available to pack.");

    let _queue = queue::fake();
    app.command(&format!("dte:pack-manual {}", ready.id))
        .await
        .assert_successful()
        .assert_error_output_contains("Packed 1 envelope(s)");
    let envelope = SiiDteEnvelope::query().first_or_fail().await?;

    app.command(&format!(
        "dte:process-envelope {} --reclaim-stale",
        envelope.id
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("processed and sent with Track ID");

    Ok(())
}
