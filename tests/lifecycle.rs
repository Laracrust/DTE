//! Drafts, sending, corrections, retries and purging.

mod common;
#[path = "common/documents.rs"]
mod documents;

use laracrust_dte::builders::{CreditNote, Invoice, InvoiceBuilder, Receipt};
use laracrust_dte::jobs::CompileDte;
use laracrust_dte::models::{SiiCaf, SiiDte, SiiDteReference};
use laracrust_dte::{
    CompanyData, DteConfig, DteError, DteStatus, DteType, Item, ReceiverData, Rut,
};
use laravel::prelude::*;
use laravel::queue;
use laravel::testing::prelude::*;

fn receiver() -> ReceiverData {
    ReceiverData::new(Rut::from_num(77_777_777), "Cliente")
        .activity("Food")
        .address("Main 1")
        .commune("Santiago")
}

fn builder() -> InvoiceBuilder {
    InvoiceBuilder::new()
        .received_by(receiver())
        .add_item(Item::new("Bread", 1_000))
}

fn error_of(error: &laravel::Error) -> &DteError {
    error.downcast_ref::<DteError>().expect("a DteError")
}

async fn stored(id: i64) -> laravel::Result<SiiDte> {
    SiiDte::find_or_fail(id).await
}

#[laravel::test(app = documents::app)]
async fn a_draft_is_rewritten_in_place_and_linked_to_its_references(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let invoice = builder().build_sync().await?;
    let draft = InvoiceBuilder::new()
        .received_by(receiver())
        .add_item(Item::new("A", 100))
        .with_metadata([("order".to_owned(), 5.into())])
        .add_reference(
            laracrust_dte::ReferenceData::new(DteType::Invoice, "1")
                .date("2020-09-27".parse().unwrap()),
        )
        .draft()
        .await?;

    assert_eq!(draft.status, DteStatus::Draft);
    assert_eq!(draft.folio, None);
    assert!(draft.xml_payload().await.is_err());

    let rows = SiiDteReference::query()
        .filter(SiiDteReference::sii_dte_id.eq(draft.id))
        .get()
        .await?;
    assert_eq!(
        rows.into_iter()
            .map(|row| row.target_dte_id)
            .collect::<Vec<_>>(),
        [Some(invoice.id)]
    );

    let again = draft
        .retry::<Invoice>()
        .await?
        .add_item(Item::new("B", 50))
        .draft()
        .await?;
    let again = stored(again.id).await?;

    assert_eq!(again.id, draft.id);
    assert_eq!(again.amount_net, 150);
    assert_eq!(again.metadata.as_ref().unwrap().0["order"], 5);
    assert_eq!(SiiDte::query().count().await?, 2);
    assert_eq!(
        SiiDteReference::query()
            .filter(SiiDteReference::sii_dte_id.eq(draft.id))
            .count()
            .await?,
        1
    );

    let error = draft.retry::<Receipt>().await.unwrap_err();
    assert_eq!(error_of(&error), &DteError::NoRetry(33));

    let built = draft.retry::<Invoice>().await?.build_sync().await?;
    assert_eq!(built.status, DteStatus::Outbox);
    assert_eq!(built.folio, Some(2));
    assert!(built.xml_document().await?.find_by_id("F2T33").is_ok());

    let error = built.retry::<Invoice>().await?.draft().await.unwrap_err();
    assert_eq!(error_of(&error), &DteError::NotDraft);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn turning_an_invoice_exempt_drops_the_folio_of_the_other_kind(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut dte = builder().build_sync().await?;
    dte = dte.fail_to_draft("test", None, "again").await?;
    assert_eq!(dte.folio, Some(1));

    let exempt = dte
        .retry::<Invoice>()
        .await?
        .as_exempt(None)
        .build_sync()
        .await?;

    assert_eq!(exempt.id, dte.id);
    assert_eq!(exempt.dte_type()?, DteType::InvoiceExempt);
    assert_eq!(exempt.folio, Some(1), "a folio of the type 34 CAF");
    let caf = SiiCaf::find_or_fail(exempt.sii_caf_id.unwrap()).await?;
    assert_eq!(caf.document_type, 34);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn retry_using_queues_and_a_terminal_document_is_not_rebuilt(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut dte = builder().build_sync().await?;
    dte = dte.fail_to_draft("test", None, "again").await?;
    let queue = queue::fake();

    let again = dte
        .retry_using::<Invoice>(|builder| builder.add_item(Item::new("B", 1)))
        .await?;

    assert_eq!(again.status, DteStatus::Pending);
    queue.assert_pushed::<CompileDte>();

    let mut rejected = stored(again.id).await?;
    rejected.transition_to(DteStatus::Rejected).await?;
    let error = rejected
        .retry::<Invoice>()
        .await?
        .build()
        .await
        .unwrap_err();
    assert_eq!(error_of(&error), &DteError::TerminalStatus);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn sending_refuses_what_it_should_and_leaves_the_document_alone(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let draft = builder().draft().await?;

    let error = draft.send().await.unwrap_err();
    assert_eq!(error_of(&error), &DteError::DraftNotSendable(draft.id));

    builder().build_sync().await?;
    let compiled = SiiDte::query()
        .filter(SiiDte::where_status(DteStatus::Outbox))
        .first_or_fail()
        .await?;
    assert_eq!(compiled.sii_dte_envelope_id, None);

    // Tests never reach SII: the upload answers a fake track id.
    let envelope = compiled.send_sync().await?;
    assert_eq!(envelope.status, laracrust_dte::EnvelopeStatus::Uploaded);
    assert_eq!(stored(compiled.id).await?.status, DteStatus::Sent);

    let queue = queue::fake();
    let queued = builder().send().await?;
    assert_eq!(queued.status, laracrust_dte::EnvelopeStatus::Pending);
    queue.assert_pushed::<laracrust_dte::jobs::ProcessEnvelope>();

    let compiled = builder().build_sync().await?;

    let mut rejected = compiled;
    rejected.transition_to(DteStatus::Rejected).await?;
    let error = rejected.send().await.unwrap_err();
    assert!(error.to_string().contains("replicate_for_retry"));

    let envelope = laracrust_dte::models::SiiDteEnvelope::factory()
        .create()
        .await?;
    let mut packed = stored(draft.id).await?;
    laravel::model::update!(packed {
        sii_dte_envelope_id: Some(envelope.id)
    })
    .await?;
    let error = packed.send().await.unwrap_err();
    assert!(matches!(
        error_of(&error),
        DteError::AlreadyInEnvelope { .. }
    ));

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_stored_document_makes_its_own_corrections(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let invoice = builder().build_sync().await?;
    let queue = queue::fake();
    let amended = invoice
        .amend(None, |note| note.with_common_use_iva(true))
        .await?;

    assert_eq!(amended.dte_type()?, DteType::CreditNote);
    assert!(amended.iva_common_use);

    let annulment = invoice.annul(Some("Wrong")).await?;
    let reference = SiiDteReference::query()
        .filter(SiiDteReference::sii_dte_id.eq(annulment.id))
        .first_or_fail()
        .await?;
    assert_eq!(reference.target_dte_id, Some(invoice.id));
    assert_eq!(reference.reference_code, Some(1));
    assert_eq!(reference.reason.as_deref(), Some("Wrong"));

    // A note has no folio until it is compiled.
    assert!(annulment.annul(None).await.is_err());
    let annulment = laracrust_dte::lifecycle::compile(stored(annulment.id).await?).await?;
    assert_eq!(annulment.annul(None).await?.dte_type()?, DteType::DebitNote);
    let discount = invoice.discount(vec![Item::new("Less", 10)], None).await?;
    assert_eq!(discount.amount_total, 12);
    let surcharge = invoice.surcharge(vec![Item::new("More", 10)], None).await?;
    assert_eq!(surcharge.dte_type()?, DteType::DebitNote);
    queue.assert_pushed::<CompileDte>();

    let error = discount.discount(Vec::new(), None).await.unwrap_err();
    assert!(error.to_string().contains("Credit Note"));
    let error = surcharge.surcharge(Vec::new(), None).await.unwrap_err();
    assert!(error.to_string().contains("Debit Note"));
    let error = discount.amend(None, |note| note).await.unwrap_err();
    assert!(error.to_string().contains("cannot be amended"));
    assert!(discount.retry::<CreditNote>().await.is_ok());

    Ok(())
}

fn local_app() -> Application {
    common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("local".to_owned());
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(CompanyData::new(documents::golden_issuer()));
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = local_app)]
async fn purge_empties_the_tables_after_confirming(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    builder().draft().await?;

    app.command("dte:purge --force").await.assert_successful();

    assert_eq!(SiiDte::query().count().await?, 0);
    assert_eq!(SiiCaf::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn purge_is_refused_outside_local_and_certification(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    app.command("dte:purge --force").await.assert_failed();
    assert_eq!(SiiCaf::query().count().await?, 8);

    Ok(())
}
