//! `dte:poll-iecv-status`: queues the polls of the books SII is working on.

use laravel::console::Console;
use laravel::console::clap;
use laravel::model::update;
use laravel::time::ToSpan;

use crate::config::DteConfig;
use crate::enums::IecvStatus;
use crate::jobs::PollIecvTrackIdJob;
use crate::models::SiiIecv;

/// Longest delay of a queued job: the ceiling of SQS.
const MAX_QUEUE_DELAY: u64 = 900;

/// Queries SII for the TrackID status of uploaded books, updating them to Accepted or Rejected.
#[derive(clap::Parser)]
#[command(name = "dte:poll-iecv-status")]
pub struct PollIecvStatusCommand {}

#[laravel::console::command]
impl PollIecvStatusCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let config = laravel::config();
        let backoff = config.section::<DteConfig>().envelopes.backoff_seconds;
        let due =
            |now| SiiIecv::where_status(IecvStatus::Uploaded) & SiiIecv::poll_at.le(Some(now));
        let books = SiiIecv::query()
            .filter(due(laravel::now().timestamp()) & SiiIecv::track_id.is_not_null())
            .order_by(SiiIecv::id.desc())
            .get()
            .await?;
        let mut dispatched: u64 = 0;

        for book in books.iter() {
            let delay = MAX_QUEUE_DELAY.min(dispatched.saturating_mul(backoff)) as i64;
            let now = laravel::now().timestamp();
            // One conditional update claims the book, so overlapping runs queue one job. A book
            // leased without delay stays due this second, as in PHP; the job writes only once.
            let leased = update!(SiiIecv::query().filter(SiiIecv::id.eq(book.id) & due(now)) {
                poll_at: Some(now + delay.seconds()),
            })
            .await?;

            if leased < 1 {
                continue;
            }

            PollIecvTrackIdJob::queue(book.id, delay).await?;
            dispatched += 1;
        }

        console.info(format!(
            "Dispatched {dispatched} polling jobs for uploaded books."
        ));

        Ok(())
    }
}
