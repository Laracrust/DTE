//! Lifecycle, relationships, factories and events of the models.

mod common;

use laracrust_dte::events::DteFailed;
use laracrust_dte::models::{
    SiiAecCession, SiiCaf, SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload, SiiDtePayload, SiiIecv,
    SiiInboundDocument, SiiInboundDocumentPayload, SiiInterchangeLog,
};
use laracrust_dte::{
    AecStatus, DteError, DteStatus, DteType, EnvelopeStatus, InboundDteStatus, Item,
    ReferenceDocumentType,
};
use laravel::db::Json;
use laravel::event;
use laravel::model::{create, update};
use laravel::prelude::*;

fn app() -> Application {
    common::configure().refresh_database().create()
}

fn draft_items() -> Option<Json<laracrust_dte::casts::Items<Item>>> {
    Some(Json(laracrust_dte::casts::Items {
        items: vec![Item::new("Milk", 1000).quantity(2)],
    }))
}

/// Makes an invoice draft with a payload holding one item of 2000.
async fn draft() -> laravel::Result<(SiiDte, SiiDtePayload)> {
    let dte = SiiDte::factory().create().await?;
    let payload = create!(SiiDtePayload::factory() {
        sii_dte_id: dte.id,
        detail_items: draft_items(),
    })
    .await?;

    Ok((dte, payload))
}

#[laravel::test(app = app)]
async fn a_final_status_is_never_changed(_app: Application) -> laravel::Result<()> {
    let mut dte = SiiDte::factory().accepted().create().await?;
    let error = dte
        .transition_to(DteStatus::Sent)
        .await
        .expect_err("accepted is final");

    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::TerminalStatus)
    );
    assert_eq!(
        SiiDte::find_or_fail(dte.id).await?.status,
        DteStatus::Accepted
    );

    dte.transition_to(DteStatus::Accepted).await?;

    let mut envelope = SiiDteEnvelope::factory().create().await?;
    envelope.transition_to(EnvelopeStatus::Failed).await?;
    assert!(
        envelope
            .transition_to(EnvelopeStatus::Sending)
            .await
            .is_err()
    );

    let mut cession = SiiAecCession::factory().create().await?;
    cession.transition_to(AecStatus::Uploaded).await?;
    assert_eq!(cession.status, AecStatus::Uploaded);

    let mut inbound = SiiInboundDocument::factory().create().await?;
    inbound.transition_to(InboundDteStatus::Forged).await?;
    assert!(
        inbound
            .transition_to(InboundDteStatus::Received)
            .await
            .is_err()
    );

    Ok(())
}

#[laravel::test(app = app)]
async fn saving_a_draft_recalculates_its_totals(_app: Application) -> laravel::Result<()> {
    let (mut dte, mut payload) = draft().await?;

    dte.save_draft(&mut payload).await?;

    let stored = SiiDte::find_or_fail(dte.id).await?;
    assert_eq!(
        (stored.amount_net, stored.amount_taxes, stored.amount_total),
        (2000, 380, 2380)
    );
    let totals = SiiDtePayload::find_or_fail(payload.id)
        .await?
        .blocks()
        .header_totals;
    assert_eq!(totals.map(|totals| totals.total), Some(2380));
    assert_eq!(stored.items().await?.len(), 1);

    Ok(())
}

#[laravel::test(app = app)]
async fn only_drafts_are_saved(_app: Application) -> laravel::Result<()> {
    let (mut dte, mut payload) = draft().await?;
    let amount = dte.amount_total;

    dte.transition_to(DteStatus::Pending).await?;

    let error = dte.save_draft(&mut payload).await.expect_err("not a draft");

    assert_eq!(error.downcast_ref::<DteError>(), Some(&DteError::NotDraft));
    assert_eq!(SiiDte::find_or_fail(dte.id).await?.amount_total, amount);

    Ok(())
}

#[laravel::test(app = app)]
async fn a_failure_returns_the_document_to_draft(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (dte, payload) = draft().await?;
    let envelope = SiiDteEnvelope::factory().create().await?;
    let mut dte = dte;
    update!(dte {
        status: DteStatus::Signing,
        sii_dte_envelope_id: Some(envelope.id),
    })
    .await?;

    let failed = dte.fail_to_draft("sign", Some("Boom"), "it broke").await?;

    assert_eq!(failed.status, DteStatus::Draft);
    assert_eq!(failed.sii_dte_envelope_id, None);
    assert_eq!(failed.folio, dte.folio, "an unseen folio is kept");
    assert!(failed.has_failure());
    assert_eq!(SiiDtePayload::find_or_fail(payload.id).await?.xml, None);
    events.assert_dispatched::<DteFailed>();

    let mut packed = failed;
    update!(packed { pack_retries: 1 }).await?;
    assert_eq!(
        packed.fail_to_draft("send", None, "again").await?.folio,
        None
    );

    let accepted = SiiDte::factory().accepted().create().await?;
    let unchanged = accepted.fail_to_draft("poll", None, "late").await?;
    assert_eq!(unchanged.status, DteStatus::Accepted);
    assert!(!unchanged.has_failure());

    Ok(())
}

#[laravel::test(app = app)]
async fn a_copy_for_retry_is_a_clean_draft(_app: Application) -> laravel::Result<()> {
    let (mut dte, _) = draft().await?;
    update!(dte {
        status: DteStatus::Rejected,
        pack_retries: 2
    })
    .await?;

    let copy = dte.replicate_for_retry().await?;

    assert_ne!(copy.id, dte.id);
    assert_eq!(copy.status, DteStatus::Draft);
    assert_eq!((copy.folio, copy.pack_retries), (None, 0));
    assert_eq!(copy.amount_total, dte.amount_total);
    assert_eq!(copy.items().await?.len(), 1);
    assert!(dte.is_replicable() && dte.is_retryable() && !dte.is_retryable_with_same_folio());
    assert_eq!(dte.remaining_pack_retries(), None);

    Ok(())
}

#[laravel::test(app = app)]
async fn relationships_load_and_annulments_conflict(_app: Application) -> laravel::Result<()> {
    let invoice = SiiDte::factory().accepted().create().await?;
    let note = SiiDte::factory().credit_note().sent().create().await?;
    create!(laracrust_dte::models::SiiDteReference {
        sii_dte_id: note.id,
        target_dte_id: Some(invoice.id),
        document_type: "33",
        reference_code: Some(1),
    })
    .await?;

    assert!(invoice.conflicting_annulment_credit_note().await?.is_none());

    let mut note = note;
    update!(note {
        status: DteStatus::Pending
    })
    .await?;
    let conflict = invoice
        .conflicting_annulment_credit_note()
        .await?
        .expect("conflicts");

    assert_eq!(
        conflict.kind(),
        Some(ReferenceDocumentType::Dte(DteType::Invoice))
    );

    let envelope = SiiDteEnvelope::factory().create().await?;
    let mut invoice = invoice;
    update!(invoice {
        sii_dte_envelope_id: Some(envelope.id)
    })
    .await?;
    create!(SiiDtePayload::factory() { sii_dte_id: invoice.id }).await?;

    let loaded = SiiDteEnvelope::query()
        .with((SiiDteEnvelope::dtes, SiiDteEnvelope::dte_payloads))
        .find_or_fail(envelope.id)
        .await?;
    assert_eq!((loaded.dtes.len(), loaded.dte_payloads.len()), (1, 1));

    let dte = SiiDte::query()
        .with((SiiDte::referenced_by, SiiDte::envelope))
        .find_or_fail(invoice.id)
        .await?;
    assert_eq!(dte.referenced_by.len(), 1);
    assert!(dte.envelope.is_some());

    Ok(())
}

#[laravel::test(app = app)]
async fn factories_and_scopes(_app: Application) -> laravel::Result<()> {
    let folios: Vec<_> = SiiDte::factory()
        .serialized(100)
        .count(2)
        .create()
        .await?
        .iter()
        .map(|dte| dte.folio)
        .collect();
    assert_eq!(folios, [Some(100), Some(101)]);

    SiiDte::factory().receipt().rejected().create().await?;
    assert_eq!(
        SiiDte::query()
            .filter(SiiDte::where_receipts())
            .count()
            .await?,
        1
    );
    assert_eq!(
        SiiDte::query()
            .filter(SiiDte::lacks_repairs())
            .count()
            .await?,
        3
    );

    let caf = SiiCaf::factory().create().await?;
    let empty = SiiCaf::factory().depleted().create().await?;
    assert_eq!(
        SiiCaf::query()
            .filter(SiiCaf::where_depleted())
            .count()
            .await?,
        1
    );
    assert_eq!(empty.folio_current, empty.folio_to);
    let hits = SiiCaf::query()
        .filter(SiiCaf::collides_with(
            &caf.issuer,
            DteType::Invoice,
            caf.folio_to,
            u32::MAX,
        ))
        .count()
        .await?;
    assert_eq!(hits, 1);

    let mut caf = caf;
    caf.mark_as_depleted().await?;
    assert!(caf.depleted_at.is_some());
    caf.mark_as_not_depleted().await?;
    assert!(SiiCaf::find_or_fail(caf.id).await?.depleted_at.is_none());

    let mut dte = SiiDte::factory().create().await?;
    update!(dte {
        sii_caf_id: Some(caf.id),
        folio: Some(5)
    })
    .await?;
    assert!(!dte.is_folio_annulled().await?);
    update!(caf {
        folio_annuled: Some(Json(vec![[4, 6]]))
    })
    .await?;
    assert!(dte.is_folio_annulled().await?);

    SiiIecv::factory().uploaded("123").create().await?;
    SiiDteEnvelopePayload::factory().create().await?;
    SiiInboundDocumentPayload::factory().create().await?;
    SiiInterchangeLog::factory().create().await?;

    Ok(())
}

#[laravel::test(app = app)]
async fn the_caf_key_stays_out_of_debug_and_json(_app: Application) -> laravel::Result<()> {
    let mut caf = SiiCaf::factory().create().await?;
    update!(caf {
        xml: laracrust_dte::models::CafXml("<RSASK>secret</RSASK>".to_owned())
    })
    .await?;
    let caf = SiiCaf::find_or_fail(caf.id).await?;

    assert_eq!(caf.xml.0, "<RSASK>secret</RSASK>");
    assert!(!format!("{caf:?}").contains("secret"));
    assert!(!serde_json::to_string(&caf)?.contains("secret"));

    Ok(())
}

#[laravel::test(app = app)]
async fn a_stale_instance_cannot_overwrite_a_final_status(
    _app: Application,
) -> laravel::Result<()> {
    let dte = SiiDte::factory().sent().create().await?;
    let mut stale = SiiDte::find_or_fail(dte.id).await?;
    let mut fresh = SiiDte::find_or_fail(dte.id).await?;
    fresh.transition_to(DteStatus::Accepted).await?;

    let error = stale
        .transition_to(DteStatus::Outbox)
        .await
        .expect_err("accepted is final");

    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::TerminalStatus)
    );
    assert_eq!(
        SiiDte::find_or_fail(dte.id).await?.status,
        DteStatus::Accepted
    );

    Ok(())
}

#[laravel::test(app = app)]
async fn global_modifiers_on_the_exempt_amount_reach_an_exempt_invoice(
    _app: Application,
) -> laravel::Result<()> {
    let modifier: laracrust_dte::GlobalModifierData = serde_json::from_value(serde_json::json!({
        "type": "D", "value_type": "%", "value": 10, "target": 1
    }))?;

    let totals = laracrust_dte::models::TotalsCalculator::new(0.19).calculate(
        &[Item::new("Milk", 1000).exempt(true)],
        &[modifier],
        DteType::InvoiceExempt,
        None,
        None,
    );

    assert_eq!((totals.exempt, totals.total), (900, 900));

    Ok(())
}

/// A CAF of folios 10 to 20, at 12, and a document holding folio 10.
async fn annullable() -> laravel::Result<(SiiCaf, SiiDte)> {
    let mut caf = SiiCaf::factory().create().await?;
    update!(caf {
        folio_from: 10_u32,
        folio_to: 20_u32,
        folio_current: 12_u32,
        folio_annuled: Some(Json(Vec::<[u32; 2]>::new())),
    })
    .await?;
    let mut dte = SiiDte::factory().create().await?;
    update!(dte {
        issuer: caf.issuer.clone(),
        sii_caf_id: Some(caf.id),
        folio: Some(10_u32),
    })
    .await?;

    Ok((caf, dte))
}

async fn annulled_folios(caf: &SiiCaf) -> laravel::Result<(Vec<[u32; 2]>, u32)> {
    let caf = SiiCaf::find_or_fail(caf.id).await?;

    Ok((
        caf.folio_annuled.map(|ranges| ranges.0).unwrap_or_default(),
        caf.folio_current,
    ))
}

#[laravel::test(app = app)]
async fn a_document_annuls_its_folio_even_below_the_pointer(
    _app: Application,
) -> laravel::Result<()> {
    let (caf, dte) = annullable().await?;
    assert!(!dte.is_folio_annulled().await?);

    dte.annul_folio("Damaged").await?;

    assert!(dte.is_folio_annulled().await?);
    assert!(
        SiiDte::find_or_fail(dte.id)
            .await?
            .is_folio_annulled()
            .await?
    );
    assert_eq!(annulled_folios(&caf).await?, (vec![[10, 10]], 12));

    Ok(())
}

#[laravel::test(app = app)]
async fn annulling_a_folio_needs_a_folio_a_caf_and_its_range(
    _app: Application,
) -> laravel::Result<()> {
    let (_, mut dte) = annullable().await?;
    let error = |result: laravel::Result<()>| result.expect_err("refused");

    update!(dte {
        folio: Some(25_u32)
    })
    .await?;
    let out_of_range = error(dte.annul_folio("").await);
    assert_eq!(
        out_of_range.to_string(),
        "The folio [25] is out of the CAF range."
    );

    update!(dte { folio: None::<u32> }).await?;
    assert!(matches!(
        error(dte.annul_folio("").await).downcast_ref::<DteError>(),
        Some(DteError::InvalidFolios(_))
    ));
    assert!(!dte.is_folio_annulled().await?);

    update!(dte {
        folio: Some(10_u32),
        sii_caf_id: None::<i64>,
    })
    .await?;
    assert!(matches!(
        error(dte.annul_folio("").await).downcast_ref::<DteError>(),
        Some(DteError::CafNotFound(_))
    ));
    assert!(!dte.is_folio_annulled().await?);

    Ok(())
}
