//! What SII answers about envelopes and documents.

mod common;
#[path = "common/documents.rs"]
mod documents;

use laracrust_dte::events::{DteAccepted, DteRejected, EnvelopeAccepted, EnvelopeRejected};
use laracrust_dte::jobs::{PollDte, PollEnvelope, SendInterchangeEnvelope};
use laracrust_dte::models::{SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload, SiiDtePayload};
use laracrust_dte::{DteConfig, DteStatus, EnvelopeStatus};
use laravel::http::client::{self, HttpFake};
use laravel::model;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::SignedDuration;
use laravel::{event, queue, storage};

const PFX: &[u8] = include_bytes!("fixtures/static/user_password_is_password.pfx");

fn certification() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
            dte.polling.delay_under_30kb = 30;
        })
        .refresh_database()
        .create()
}

/// Keeps pushed polls queued: a `sync` queue would be left to the poll command.
fn queued() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
            dte.polling.delay_under_30kb = 30;
        })
        .refresh_database()
        .with_envs([
            ("DATABASE_URL", common::database_url().as_str()),
            ("DB_MAX_CONNECTIONS", "1"),
            ("QUEUE_CONNECTION", "discard"),
        ])
        .create()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn soap(operation: &str, result: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><e xmlns:ns1=\"http://DefaultNamespace\"><ns1:{operation}Response>\
         <{operation}Return>{}</{operation}Return></ns1:{operation}Response></e>",
        escape(result)
    )
}

fn sii(body: &str) -> String {
    format!(
        "<SII:RESPUESTA xmlns:SII=\"http://www.sii.cl/XMLSchema\"><SII:RESP_BODY>{body}\
         </SII:RESP_BODY></SII:RESPUESTA>"
    )
}

/// Puts the certificate on a fake disk; once per test.
async fn certificate_on_disk() -> laravel::Result<()> {
    storage::fake("local")?
        .put("dte/certificate.p12", PFX)
        .await?;

    Ok(())
}

/// Answers the token exchange of SOAP and REST, then the given status queries.
async fn answering(up: &str, dte: &str, boleta: serde_json::Value) -> laravel::Result<HttpFake> {
    let auth =
        |name: &str, value: &str| sii(&format!("<ESTADO>00</ESTADO><{name}>{value}</{name}>"));

    Ok(client::fake()
        .with("*CrSeed.jws", soap("getSeed", &auth("SEMILLA", "1")))
        .with(
            "*GetTokenFromSeed.jws",
            soap("getToken", &auth("TOKEN", "t")),
        )
        .with("*semilla", auth("SEMILLA", "1"))
        .with("*token", auth("TOKEN", "t"))
        .with("*QueryEstUp.jws", soap("getEstUp", up))
        .with("*QueryEstDte.jws", soap("getEstDte", dte))
        .with("*boleta.electronica*", boleta))
}

/// An uploaded envelope holding `count` sent documents.
async fn uploaded(
    kind: &str,
    count: usize,
    retries: u8,
) -> laravel::Result<(SiiDteEnvelope, Vec<SiiDte>)> {
    let mut envelope = SiiDteEnvelope::factory().create().await?;
    model::update!(envelope {
        kind: kind.to_owned(),
        status: EnvelopeStatus::Uploaded,
        track_id: Some(format!("t{}", envelope.id)),
        poll_at: Some(laravel::now().timestamp()),
    })
    .await?;
    model::create!(SiiDteEnvelopePayload {
        sii_dte_envelope_id: envelope.id,
        xml: "<EnvioDTE/>",
    })
    .await?;
    let mut dtes = Vec::new();

    for _ in 0..count {
        let factory = SiiDte::factory();
        let factory = if kind == "boleta" {
            factory.receipt()
        } else {
            factory.invoice()
        };
        let mut dte = factory.create().await?;
        model::update!(dte {
            status: DteStatus::Sent,
            pack_retries: retries,
            sii_dte_envelope_id: Some(envelope.id),
        })
        .await?;
        model::create!(SiiDtePayload { sii_dte_id: dte.id }).await?;
        dtes.push(dte);
    }

    Ok((envelope, dtes))
}

async fn envelope(id: i64) -> laravel::Result<SiiDteEnvelope> {
    SiiDteEnvelope::find_or_fail(id).await
}

async fn dte(id: i64) -> laravel::Result<SiiDte> {
    SiiDte::find_or_fail(id).await
}

/// Runs one attempt of the envelope poll, as a worker would.
async fn poll(app: &Application, id: i64) {
    app.job(PollEnvelope { envelope_id: id })
        .await
        .assert_succeeded();
}

/// Runs one attempt of the document poll.
async fn poll_dte(app: &Application, id: i64) {
    app.job(PollDte { dte_id: id }).await.assert_succeeded();
}

#[laravel::test(app = certification)]
async fn a_processed_envelope_accepts_its_documents(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(
        &sii("<ESTADO>EPR</ESTADO><RECHAZADOS>0</RECHAZADOS><REPAROS>0</REPAROS>"),
        "",
        serde_json::json!({}),
    )
    .await?;
    let (sent, dtes) = uploaded("dte", 2, 0).await?;
    let events = event::fake();

    poll(&app, sent.id).await;

    let accepted = envelope(sent.id).await?;
    assert_eq!(accepted.status, EnvelopeStatus::Accepted);
    assert!(accepted.accepted_at.is_some() && accepted.repairs.is_none());
    assert_eq!(dte(dtes[0].id).await?.status, DteStatus::Accepted);
    events.assert_dispatched::<EnvelopeAccepted>();
    events.assert_dispatched_times::<DteAccepted>(2);

    // Resolved envelopes are not asked about again.
    poll(&app, sent.id).await;
    events.assert_dispatched_times::<EnvelopeAccepted>(1);

    Ok(())
}

/// Certification with the automatic interchange mail turned off.
fn without_auto_send() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
            dte.dim.auto_send_interchange = false;
        })
        .refresh_database()
        .create()
}

/// Accepts an envelope and returns how many interchange sends were queued.
async fn sends_after_acceptance(app: &Application) -> laravel::Result<usize> {
    certificate_on_disk().await?;
    let _http = answering(
        &sii("<ESTADO>EPR</ESTADO><RECHAZADOS>0</RECHAZADOS><REPAROS>0</REPAROS>"),
        "",
        serde_json::json!({}),
    )
    .await?;
    let (sent, _) = uploaded("dte", 1, 0).await?;
    let queue = queue::fake().only::<SendInterchangeEnvelope>();

    poll(app, sent.id).await;

    Ok(queue.pushed::<SendInterchangeEnvelope>().len())
}

#[laravel::test(app = certification)]
async fn an_accepted_envelope_is_sent_to_its_receivers(app: Application) -> laravel::Result<()> {
    assert_eq!(sends_after_acceptance(&app).await?, 1);

    Ok(())
}

#[laravel::test(app = without_auto_send)]
async fn the_interchange_mail_can_be_turned_off(app: Application) -> laravel::Result<()> {
    assert_eq!(sends_after_acceptance(&app).await?, 0);

    Ok(())
}

#[laravel::test(app = certification)]
async fn flagged_documents_are_asked_one_by_one(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(
        &sii("<ESTADO>EPR</ESTADO><RECHAZADOS>1</RECHAZADOS><REPAROS>0</REPAROS>"),
        "",
        serde_json::json!({}),
    )
    .await?;
    let (sent, dtes) = uploaded("dte", 2, 0).await?;
    let queue = queue::fake().only::<PollDte>();

    poll(&app, sent.id).await;

    let accepted = envelope(sent.id).await?;
    assert_eq!(accepted.status, EnvelopeStatus::Accepted);
    assert_eq!(accepted.repairs.unwrap().0["RESP_BODY"]["RECHAZADOS"], "1");
    assert_eq!(dte(dtes[0].id).await?.status, DteStatus::Sent);
    queue.assert_pushed_times::<PollDte>(2);

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_rejected_envelope_frees_or_rejects_its_documents(
    app: Application,
) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(&sii("<ESTADO>RCT</ESTADO>"), "", serde_json::json!({})).await?;
    let (first, kept) = uploaded("dte", 1, 0).await?;
    let (second, spent) = uploaded("dte", 1, 3).await?;
    let events = event::fake();

    poll(&app, first.id).await;
    poll(&app, second.id).await;

    assert_eq!(envelope(first.id).await?.status, EnvelopeStatus::Rejected);
    assert!(envelope(first.id).await?.rejected_at.is_some());
    let freed = dte(kept[0].id).await?;
    assert_eq!(freed.status, DteStatus::Outbox);
    assert_eq!(freed.pack_retries, 1);
    assert_eq!(freed.sii_dte_envelope_id, None);
    assert_eq!(dte(spent[0].id).await?.status, DteStatus::Rejected);
    events.assert_dispatched_times::<EnvelopeRejected>(2);
    events.assert_dispatched_times::<DteRejected>(1);

    Ok(())
}

#[laravel::test(app = queued)]
async fn a_processing_envelope_is_asked_again_later(app: Application) -> laravel::Result<()> {
    app.travel_to(laravel::now().timestamp());
    certificate_on_disk().await?;
    let _http = answering(&sii("<ESTADO>PRD</ESTADO>"), "", serde_json::json!({})).await?;
    let (sent, _) = uploaded("dte", 1, 0).await?;
    let queue = queue::fake();

    poll(&app, sent.id).await;

    // Two minutes for a small envelope, plus the configured 30 seconds.
    let delay = SignedDuration::from_secs(150);
    queue.assert_pushed_where::<PollEnvelope>(|job| job.delay() == delay);
    assert_eq!(envelope(sent.id).await?.status, EnvelopeStatus::Uploaded);
    assert!(envelope(sent.id).await?.poll_at > Some(laravel::now().timestamp()));

    Ok(())
}

#[laravel::test(app = certification)]
async fn an_unknown_state_or_a_failure_changes_nothing(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(&sii("<ESTADO>ZZZ</ESTADO>"), "", serde_json::json!({})).await?;
    let (sent, _) = uploaded("dte", 1, 0).await?;

    poll(&app, sent.id).await;
    assert_eq!(envelope(sent.id).await?.status, EnvelopeStatus::Uploaded);

    let _failing = client::fake().with("*", 403);
    app.job(PollEnvelope {
        envelope_id: sent.id,
    })
    .await
    .assert_failed();
    assert_eq!(envelope(sent.id).await?.status, EnvelopeStatus::Uploaded);

    Ok(())
}

#[laravel::test(app = certification)]
async fn receipt_envelopes_follow_the_rest_answer(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(
        "",
        "",
        serde_json::json!({ "estado": "EPR", "estadistica": [{ "rechazados": 0, "reparos": "1" }] }),
    )
    .await?;
    let (sent, _) = uploaded("boleta", 1, 0).await?;
    let queue = queue::fake().only::<PollDte>();

    poll(&app, sent.id).await;

    let accepted = envelope(sent.id).await?;
    assert_eq!(accepted.status, EnvelopeStatus::Accepted);
    assert_eq!(accepted.repairs.unwrap().0["estado"], "EPR");
    queue.assert_pushed_times::<PollDte>(1);

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_receipt_envelope_accepted_with_repairs_asks_each_document(
    app: Application,
) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering("", "", serde_json::json!({ "estado": "RPR" })).await?;
    let (sent, _) = uploaded("boleta", 1, 0).await?;
    let queue = queue::fake().only::<PollDte>();

    poll(&app, sent.id).await;

    assert!(envelope(sent.id).await?.is_accepted_with_repairs());
    queue.assert_pushed_times::<PollDte>(1);

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_sync_queue_leaves_a_busy_envelope_to_the_command(
    app: Application,
) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(&sii("<ESTADO>PRD</ESTADO>"), "", serde_json::json!({})).await?;
    let (sent, _) = uploaded("dte", 1, 0).await?;

    // A poll that queued itself again would overflow the stack here.
    PollEnvelope {
        envelope_id: sent.id,
    }
    .dispatch()
    .await?;

    let polled = envelope(sent.id).await?;
    assert_eq!(polled.status, EnvelopeStatus::Uploaded);
    assert!(polled.poll_at > Some(laravel::now().timestamp()));

    poll(&app, sent.id).await;

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_sync_queue_asks_an_undecided_document_once(_app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let http = answering("", &sii("<ESTADO>UNKNOWN</ESTADO>"), serde_json::json!({})).await?;
    let (_, dtes) = uploaded("dte", 1, 0).await?;
    let mut sent = dtes[0].clone();
    model::update!(sent {
        issued_on: Some("2026-08-06".parse::<laravel::time::civil::Date>()?)
    })
    .await?;

    PollDte { dte_id: sent.id }.dispatch().await?;

    assert_eq!(dte(sent.id).await?.status, DteStatus::Sent);
    http.assert_sent(|request| request.url().ends_with("QueryEstDte.jws"));

    Ok(())
}

#[laravel::test(app = queued)]
async fn a_busy_receipt_envelope_waits_what_sii_asks(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering("", "", serde_json::json!({ "estado": "SOK" })).await?;
    let (sent, _) = uploaded("boleta", 1, 0).await?;
    let queue = queue::fake();

    poll(&app, sent.id).await;

    queue.assert_pushed_where::<PollEnvelope>(|job| job.delay() == SignedDuration::from_secs(10));

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_document_poll_applies_the_verdict(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    for (answer, expected) in [
        ("<ESTADO>DOK</ESTADO>", DteStatus::Accepted),
        ("<ESTADO>FAU</ESTADO>", DteStatus::Rejected),
        ("<ERR_CODE>-3</ERR_CODE>", DteStatus::Rejected),
        ("<ESTADO>UNKNOWN</ESTADO>", DteStatus::Sent),
    ] {
        let _http = answering("", &sii(answer), serde_json::json!({})).await?;
        let (_, dtes) = uploaded("dte", 1, 0).await?;
        let mut sent = dtes[0].clone();
        model::update!(sent {
            issued_on: Some("2026-08-06".parse::<laravel::time::civil::Date>()?)
        })
        .await?;

        poll_dte(&app, sent.id).await;

        let polled = dte(sent.id).await?;
        assert_eq!(polled.status, expected, "{answer}");
        assert_eq!(
            polled.accepted_at.is_some(),
            expected == DteStatus::Accepted
        );
        let payload = SiiDtePayload::query()
            .filter(SiiDtePayload::sii_dte_id.eq(sent.id))
            .first_or_fail()
            .await?;
        assert!(payload.sii_response.unwrap().contains(answer));
    }

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_receipt_poll_reads_the_json_state(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    for (state, expected) in [
        ("DOK", DteStatus::Accepted),
        ("RCH", DteStatus::Rejected),
        ("RPR", DteStatus::Accepted),
        ("RLV", DteStatus::Accepted),
        ("???", DteStatus::Sent),
    ] {
        let _http = answering("", "", serde_json::json!({ "estado": state })).await?;
        let (_, dtes) = uploaded("boleta", 1, 0).await?;
        let events = event::fake();

        poll_dte(&app, dtes[0].id).await;

        let polled = dte(dtes[0].id).await?;
        assert_eq!(polled.status, expected, "{state}");
        let repairs = polled.repairs.map(|repairs| repairs.0["estado"].clone());
        let decided = expected != DteStatus::Sent;
        assert_eq!(repairs, decided.then(|| state.into()), "{state}");
        // A final document is left alone.
        if expected != DteStatus::Sent {
            poll_dte(&app, dtes[0].id).await;
            let total = if expected == DteStatus::Accepted {
                1
            } else {
                0
            };
            events.assert_dispatched_times::<DteAccepted>(total);
            events.assert_dispatched_times::<DteRejected>(1 - total);
        }
    }

    Ok(())
}

#[laravel::test(app = certification)]
async fn the_command_leases_due_envelopes_and_caps_the_delay(
    app: Application,
) -> laravel::Result<()> {
    // MySQL rounds stored moments, and counts a write of the same values as no row changed, so
    // the clock stands on whole seconds and moves between writes.
    app.freeze_second();
    for _ in 0..17 {
        uploaded("dte", 0, 0).await?;
    }
    let queue = queue::fake();
    app.travel(SignedDuration::from_secs(1));

    app.command("dte:poll-track-status")
        .await
        .assert_successful()
        .assert_error_output_contains("Dispatched 17 polling jobs");

    queue.assert_pushed_times::<PollEnvelope>(17);
    queue.assert_pushed_where::<PollEnvelope>(|job| job.delay() == SignedDuration::from_secs(900));

    // Leased: the first one is due at once, the others not until their delay passes.
    app.travel(SignedDuration::from_secs(1));
    app.command("dte:poll-track-status")
        .await
        .assert_error_output_contains("Dispatched 1 polling jobs");

    Ok(())
}

/// Accepts every document while SII is still answering, as a faster poll would.
struct AcceptingMeanwhile;

#[async_trait::async_trait]
impl laracrust_dte::contracts::TokenProvider for AcceptingMeanwhile {
    async fn token(
        &self,
        _issuer: &laracrust_dte::Rut,
        _base_url: Option<&str>,
    ) -> laravel::Result<laracrust_dte::data::Token> {
        model::update!(SiiDte::query().filter(SiiDte::id.gt(0_i64)) {
            status: DteStatus::Accepted,
        })
        .await?;

        Ok(laracrust_dte::data::Token::new("t", i64::MAX))
    }

    async fn refresh(
        &self,
        issuer: &laracrust_dte::Rut,
        base_url: Option<&str>,
    ) -> laravel::Result<laracrust_dte::data::Token> {
        self.token(issuer, base_url).await
    }
}

fn overtaken() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
        })
        .with_services(|app| {
            app.singleton_as(async |_app| {
                Ok(std::sync::Arc::new(AcceptingMeanwhile)
                    as std::sync::Arc<
                        dyn laracrust_dte::contracts::TokenProvider,
                    >)
            });
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = overtaken)]
async fn a_late_verdict_does_not_overwrite_an_accepted_document(
    app: Application,
) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering("", &sii("<ESTADO>FAU</ESTADO>"), serde_json::json!({})).await?;
    let (_, dtes) = uploaded("dte", 1, 0).await?;
    let mut sent = dtes[0].clone();
    model::update!(sent {
        issued_on: Some("2026-08-06".parse::<laravel::time::civil::Date>()?)
    })
    .await?;
    let events = event::fake();

    poll_dte(&app, sent.id).await;

    assert_eq!(dte(sent.id).await?.status, DteStatus::Accepted);
    events.assert_dispatched_times::<DteRejected>(0);

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_rejected_envelope_keeps_accepted_documents(app: Application) -> laravel::Result<()> {
    certificate_on_disk().await?;
    let _http = answering(&sii("<ESTADO>RCT</ESTADO>"), "", serde_json::json!({})).await?;
    let (sent, dtes) = uploaded("dte", 1, 0).await?;
    let mut accepted = dtes[0].clone();
    model::update!(accepted {
        status: DteStatus::Accepted
    })
    .await?;

    poll(&app, sent.id).await;

    let kept = dte(accepted.id).await?;
    assert_eq!(kept.status, DteStatus::Accepted);
    assert_eq!(kept.sii_dte_envelope_id, Some(sent.id));

    Ok(())
}
