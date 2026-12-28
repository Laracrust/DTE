//! Asks SII what became of an uploaded envelope.

use laravel::db;
use laravel::model::update;
use laravel::queue::{Queueable, job};
use laravel::time::SignedDuration;
use serde_json::Value;

use super::{PollDte, SendInterchangeEnvelope, tracking_runs_inline, xml_to_json};
use crate::config::DteConfig;
use crate::encoding::to_latin1;
use crate::enums::{DteStatus, EnvelopeStatus};
use crate::events::{DteAccepted, DteRejected, EnvelopeAccepted, EnvelopeRejected};
use crate::gateways::{BoletaRestGateway, SoapGateway};
use crate::models::{SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload};
use crate::xml::XmlDocument;

/// `ESTADO` codes with which SII refuses an envelope.
const REJECTED: [&str; 6] = ["RSC", "RCT", "REC", "RCH", "RPR", "RFR"];

/// `ESTADO` codes of an envelope SII is still working on.
const PROCESSING: [&str; 3] = ["PRD", "SOK", "CRT"];

/// Queries the status of an uploaded envelope and applies it to the envelope and its documents.
#[derive(Queueable)]
pub struct PollEnvelope {
    /// Key of the envelope.
    pub envelope_id: i64,
}

#[job(
    tries = 5,
    backoff = [30.seconds(), 60.seconds(), 2.minutes(), 5.minutes(), 10.minutes()],
    timeout = 2.minutes()
)]
impl PollEnvelope {
    async fn handle(self) -> laravel::Result<()> {
        let envelope = fresh(self.envelope_id).await?;

        if !pollable(&envelope) {
            return Ok(());
        }

        poll(envelope).await.inspect_err(|error| {
            tracing::error!(envelope_id = self.envelope_id, %error, "Failed to poll the track id.");
        })
    }
}

/// Whether there is still a status to ask for.
fn pollable(envelope: &SiiDteEnvelope) -> bool {
    envelope.status == EnvelopeStatus::Uploaded
        && envelope
            .track_id
            .as_deref()
            .is_some_and(|id| !id.trim().is_empty())
}

/// The stored envelope, read from the write connection.
async fn fresh(id: i64) -> laravel::Result<SiiDteEnvelope> {
    SiiDteEnvelope::query()
        .use_write_connection()
        .find_or_fail(id)
        .await
}

/// Asks the gateway of the envelope's family and acts on the answer.
async fn poll(envelope: SiiDteEnvelope) -> laravel::Result<()> {
    crate::boxed(async move {
        if envelope.is_receipt() {
            let status = BoletaRestGateway.track_status(&envelope).await?;

            if status.is_processed() {
                let with_repairs = status.is_accepted_with_repairs();
                let raw = status.raw;
                let count = |key: &str| -> u64 {
                    raw["estadistica"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|row| number(&row[key]))
                        .sum()
                };
                let flagged = with_repairs || count("rechazados") + count("reparos") > 0;
                let repairs = flagged.then(|| (raw.clone(), raw.to_string()));

                return accept(envelope.id, repairs).await;
            }
            if status.is_rejected() {
                return reject(envelope.id).await;
            }
            if status.is_processing() {
                return wait(envelope, status.retry_after).await;
            }

            tracing::warn!(
                envelope_id = envelope.id,
                raw = %status.raw,
                "Unknown SII boleta track ID status received."
            );

            return Ok(());
        }

        let track_id = envelope.track_id.as_deref().unwrap_or_default();
        let xml = SoapGateway
            .envelope_status(&envelope.issuer, track_id)
            .await?;
        let has = |code: &str| xml.contains(&format!("<ESTADO>{code}</ESTADO>"));

        if has("EPR") {
            let document = XmlDocument::parse(xml.trim())?;
            let count = |name: &str| -> u64 {
                document
                    .find_by_name(name)
                    .first()
                    .and_then(|&node| document.text(node).trim().parse().ok())
                    .unwrap_or(0)
            };
            let flagged = count("RECHAZADOS") + count("REPAROS") > 0;
            let repairs = match flagged {
                true => Some((xml_to_json(&document)?, xml.clone())),
                false => None,
            };

            return accept(envelope.id, repairs).await;
        }
        if REJECTED.iter().any(|code| has(code)) {
            return reject(envelope.id).await;
        }
        if PROCESSING.iter().any(|code| has(code)) {
            return wait(envelope, 0).await;
        }

        tracing::warn!(envelope_id = envelope.id, %xml, "Unknown SII track ID status received.");

        Ok(())
    })
    .await
}

/// A count SII writes as a number or as text.
fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .unwrap_or(0)
}

/// Locks the envelope and returns it while it is still pollable; a concurrent poll wins.
async fn lock(id: i64) -> laravel::Result<Option<SiiDteEnvelope>> {
    let envelope = SiiDteEnvelope::query()
        .lock_for_update()
        .find_or_fail(id)
        .await?;

    if !pollable(&envelope) {
        tracing::warn!(
            envelope_id = id,
            "Skipping envelope status decision: envelope already resolved by a concurrent poll."
        );
        return Ok(None);
    }

    Ok(Some(envelope))
}

/// The documents of an envelope.
async fn documents(envelope_id: i64) -> laravel::Result<Vec<SiiDte>> {
    Ok(SiiDte::query()
        .use_write_connection()
        .filter(SiiDte::sii_dte_envelope_id.eq(envelope_id))
        .get()
        .await?
        .into_iter()
        .collect())
}

/// Marks the envelope accepted. With `repairs` (SII's answer, parsed and raw) some documents were
/// refused or flagged, and each is asked about; without, all are accepted.
async fn accept(id: i64, repairs: Option<(Value, String)>) -> laravel::Result<()> {
    db::transaction(async |_| {
        let Some(mut envelope) = lock(id).await? else {
            return Ok(());
        };

        match &repairs {
            Some((parsed, raw)) => {
                update!(envelope {
                    repairs: Some(laravel::db::Json(parsed.clone()))
                })
                .await?;

                if let Some(mut payload) = SiiDteEnvelopePayload::query()
                    .use_write_connection()
                    .filter(SiiDteEnvelopePayload::sii_dte_envelope_id.eq(id))
                    .first()
                    .await?
                {
                    update!(payload {
                        sii_response: Some(raw.clone())
                    })
                    .await?;
                }

                for dte in documents(id).await? {
                    PollDte { dte_id: dte.id }.dispatch().await?;
                }
            }
            None => {
                let now = laravel::now().timestamp();

                for mut dte in documents(id).await? {
                    if dte.status.is_terminal_state() {
                        continue;
                    }

                    update!(dte {
                        status: DteStatus::Accepted,
                        accepted_at: Some(now),
                    })
                    .await?;

                    DteAccepted { dte }.dispatch().await?;
                }
            }
        }

        update!(envelope {
            status: EnvelopeStatus::Accepted,
            accepted_at: Some(laravel::now().timestamp()),
        })
        .await?;

        EnvelopeAccepted { envelope }.dispatch().await?;

        // Queued after the commit, as jobs dispatched in a transaction are.
        if laravel::config()
            .section::<DteConfig>()
            .dim
            .auto_send_interchange
        {
            SendInterchangeEnvelope { envelope_id: id }
                .dispatch()
                .await?;
        }

        Ok(())
    })
    .await
}

/// Marks the envelope rejected and frees its documents for another one, or rejects those out of
/// retries.
async fn reject(id: i64) -> laravel::Result<()> {
    db::transaction(async |_| {
        let Some(mut envelope) = lock(id).await? else {
            return Ok(());
        };
        let now = laravel::now().timestamp();
        let maximum = laravel::config()
            .section::<DteConfig>()
            .envelopes
            .max_retries;

        update!(envelope {
            status: EnvelopeStatus::Rejected,
            rejected_at: Some(now),
        })
        .await?;

        EnvelopeRejected {
            envelope: envelope.clone(),
        }
        .dispatch()
        .await?;

        for mut dte in documents(id).await? {
            // A document SII already ruled on keeps its verdict and its envelope.
            if dte.status.is_terminal_state() {
                continue;
            }

            if u32::from(dte.pack_retries) < maximum {
                update!(dte {
                    pack_retries: dte.pack_retries.saturating_add(1),
                    sii_dte_envelope_id: None::<i64>,
                    status: DteStatus::Outbox,
                })
                .await?;
            } else {
                update!(dte {
                    status: DteStatus::Rejected,
                    rejected_at: Some(now),
                })
                .await?;

                DteRejected { dte }.dispatch().await?;
            }
        }

        Ok(())
    })
    .await
}

/// Asks again later: after the seconds SII asked for, else the minimum for the envelope's size.
async fn wait(mut envelope: SiiDteEnvelope, retry_after: u64) -> laravel::Result<()> {
    let seconds = match retry_after {
        0 => minimum_delay(envelope.id).await?,
        seconds => seconds,
    };
    let delay = SignedDuration::from_secs(i64::try_from(seconds).unwrap_or(i64::MAX));

    // Keeps the scheduler from asking before the job below does.
    update!(envelope {
        poll_at: Some(laravel::now().timestamp() + delay)
    })
    .await?;

    // A `sync` queue ignores delays and would ask again at once, forever: the command polls then.
    if tracking_runs_inline() {
        return Ok(());
    }

    let config = laravel::config();
    let target = &config.section::<DteConfig>().queue.track;
    let mut job = PollEnvelope {
        envelope_id: envelope.id,
    }
    .dispatch()
    .delay(delay);

    if let Some(connection) = &target.connection {
        job = job.on_connection(connection);
    }
    if let Some(name) = &target.name {
        job = job.on_queue(name);
    }

    job.await?;

    Ok(())
}

/// SII asks for 2 minutes under 30 KB and 6 minutes from there, plus the configured extra.
async fn minimum_delay(envelope_id: i64) -> laravel::Result<u64> {
    let size = SiiDteEnvelopePayload::query()
        .use_write_connection()
        .filter(SiiDteEnvelopePayload::sii_dte_envelope_id.eq(envelope_id))
        .first()
        .await?
        .map_or(30 * 1024, |payload| to_latin1(&payload.xml).len());
    let config = laravel::config();
    let polling = &config.section::<DteConfig>().polling;

    Ok(if size < 30 * 1024 {
        120 + polling.delay_under_30kb
    } else {
        360 + polling.delay_over_30kb
    })
}
