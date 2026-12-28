//! `dte:poll-track-status`: queues the status query of uploaded envelopes.

use laravel::console::Console;
use laravel::console::clap;
use laravel::model::update;
use laravel::time::SignedDuration;

use crate::config::DteConfig;
use crate::enums::EnvelopeStatus;
use crate::jobs::PollEnvelope;
use crate::models::SiiDteEnvelope;

/// Longest delay in seconds a queued job may use: the ceiling of SQS.
const MAX_QUEUE_DELAY_SECONDS: u64 = 900;

/// Queries SII for TrackID status, updating envelope to Accepted or Rejected.
#[derive(clap::Parser)]
#[command(name = "dte:poll-track-status")]
pub struct PollTrackStatus {}

#[laravel::console::command]
impl PollTrackStatus {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let config = laravel::config();
        let dte = config.section::<DteConfig>();
        let now = laravel::now().timestamp();
        let due: Vec<SiiDteEnvelope> = SiiDteEnvelope::query()
            .filter(
                SiiDteEnvelope::where_status(EnvelopeStatus::Uploaded)
                    & SiiDteEnvelope::track_id.is_not_null()
                    & SiiDteEnvelope::poll_at.le(now),
            )
            .order_by(SiiDteEnvelope::id.desc())
            .get()
            .await?
            .into_iter()
            .collect();
        let mut dispatched: u64 = 0;

        for envelope in due {
            let seconds = dte
                .envelopes
                .backoff_seconds
                .saturating_mul(dispatched)
                .min(MAX_QUEUE_DELAY_SECONDS);
            let delay = SignedDuration::from_secs(seconds as i64);
            // A conditional update, so overlapping runs never queue an envelope twice.
            let leased = update!(
                SiiDteEnvelope::query().filter(
                    SiiDteEnvelope::id.eq(envelope.id) & SiiDteEnvelope::poll_at.le(now)
                ) {
                    poll_at: Some(now + delay),
                }
            )
            .await?;

            if leased < 1 {
                continue;
            }

            let mut job = PollEnvelope {
                envelope_id: envelope.id,
            }
            .dispatch()
            .delay(delay);

            if let Some(connection) = &dte.queue.track.connection {
                job = job.on_connection(connection);
            }
            if let Some(name) = &dte.queue.track.name {
                job = job.on_queue(name);
            }

            job.await?;
            dispatched += 1;
        }

        console.info(format!(
            "Dispatched {dispatched} polling jobs for uploaded envelopes."
        ));

        Ok(())
    }
}
