//! Asking SII how a book went.

use laravel::config::queue::ConnectionConfig;
use laravel::db::{self, Json};
use laravel::model::update;
use laravel::queue::{Queueable, job};
use laravel::time::ToSpan;
use serde_json::Value;

use crate::config::DteConfig;
use crate::data::IecvTrackStatus;
use crate::enums::IecvStatus;
use crate::events::{IecvAccepted, IecvRejected};
use crate::gateways::IecvGateway;
use crate::iecv::off_task;
use crate::models::SiiIecv;

/// Seconds before asking again about a book in process: the floor SII sets for files of 30 KB and
/// more, which books are.
const PROCESSING_DELAY: i64 = 360;

/// Applies SII's verdict on an uploaded book: see [`IecvGateway::status`].
#[derive(Queueable)]
pub struct PollIecvTrackIdJob {
    /// Key of the book.
    pub book_id: i64,
}

impl PollIecvTrackIdJob {
    /// Pushes a poll of the book onto the tracking queue, `delay` seconds from now.
    pub(crate) async fn queue(book_id: i64, delay: i64) -> laravel::Result<()> {
        let config = laravel::config();
        let target = &config.section::<DteConfig>().queue.track;
        let mut job = PollIecvTrackIdJob { book_id }
            .dispatch()
            .delay(delay.seconds());

        if let Some(connection) = &target.connection {
            job = job.on_connection(connection);
        }
        if let Some(name) = &target.name {
            job = job.on_queue(name);
        }

        job.await?;

        Ok(())
    }
}

#[job(
    tries = 5,
    backoff = [30.seconds(), 1.minutes(), 2.minutes(), 5.minutes(), 10.minutes()],
    timeout = 2.minutes(),
)]
impl PollIecvTrackIdJob {
    async fn handle(self) -> laravel::Result<()> {
        let book = SiiIecv::query()
            .use_write_connection()
            .find_or_fail(self.book_id)
            .await?;

        if !is_pollable(&book) {
            return Ok(());
        }

        let track_id = book.track_id.clone().unwrap_or_default();
        let status = {
            let queried = book.clone();
            off_task(move || async move { IecvGateway.status(&queried).await }).await
        }
        .inspect_err(|error| {
            tracing::error!(%error, "Failed to poll TrackID {track_id}.");
        })?;

        if status.is_accepted() || status.is_rejected() {
            decide(book.id, status).await?;
        } else if status.is_processing() {
            reschedule(book.id).await?;
        } else {
            tracing::warn!(
                "Unknown SII book status received for track ID {track_id}: {}",
                status.raw
            );
        }

        Ok(())
    }
}

/// Whether SII can still be asked about the book.
fn is_pollable(book: &SiiIecv) -> bool {
    book.status == IecvStatus::Uploaded && book.track_id.as_deref().is_some_and(|id| !id.is_empty())
}

/// Writes an accepted or rejected verdict under a row lock, so that a second poll writes nothing.
async fn decide(book_id: i64, status: IecvTrackStatus) -> laravel::Result<()> {
    db::transaction(async |_| {
        let mut book = SiiIecv::query()
            .lock_for_update()
            .find_or_fail(book_id)
            .await?;

        if !is_pollable(&book) {
            tracing::warn!(
                book_id,
                status = book.status.value(),
                "Skipping book status decision: book already resolved by a concurrent poll."
            );

            return Ok(());
        }

        // An accepted file may still carry errors of the book, which are kept.
        let errors = status
            .has_book_errors()
            .then(|| Json(Value::from(status.errors.clone())));
        let now = Some(laravel::now().timestamp());

        if status.is_accepted() {
            if status.has_book_errors() {
                tracing::warn!(
                    book_id,
                    "The SII accepted the book but reported errors: {}",
                    status.errors.join("; ")
                );
            }
            update!(book {
                status: IecvStatus::Accepted,
                accepted_at: now,
                errors,
            })
            .await?;
            IecvAccepted { book }.dispatch().await?;
        } else {
            update!(book {
                status: IecvStatus::Rejected,
                rejected_at: now,
                errors,
            })
            .await?;
            IecvRejected { book }.dispatch().await?;
        }

        Ok(())
    })
    .await
}

/// Whether the tracking queue runs jobs as they are dispatched.
fn runs_inline() -> bool {
    let config = laravel::config();
    let target = &config.section::<DteConfig>().queue.track;
    let name = target.connection.as_ref().unwrap_or(&config.queue.default);

    matches!(
        config.queue.connections.get(name),
        Some(ConnectionConfig::Sync)
    )
}

/// Postpones a book in process and queues the next poll.
async fn reschedule(book_id: i64) -> laravel::Result<()> {
    let due = laravel::now().timestamp() + PROCESSING_DELAY.seconds();
    let moved = update!(
        SiiIecv::query().filter(
            SiiIecv::id.eq(book_id) & SiiIecv::where_status(IecvStatus::Uploaded)
        ) {
            poll_at: Some(due),
        }
    )
    .await?;

    // A `sync` queue ignores delays and would ask again at once, forever: the command polls then.
    if moved > 0 && !runs_inline() {
        PollIecvTrackIdJob::queue(book_id, PROCESSING_DELAY).await?;
    }

    Ok(())
}
