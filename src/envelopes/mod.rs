//! Envelopes that carry documents to SII: assembly, packing and upload.

mod assembly;
mod packing;
mod receipt;
mod send;

pub use assembly::{assemble, assemble_for_sharing};
pub use packing::{pack_manual, pack_ready};
pub use send::{ProcessOptions, process_envelope, reclaim_stale};

use laravel::model::create;
use laravel::time::civil::Date;

use crate::config::DteConfig;
use crate::contracts::{IssuerResolver, SenderResolver};
use crate::data::IssuerData;
use crate::enums::EnvelopeStatus;
use crate::error::DteError;
use crate::jobs::ProcessEnvelope;
use crate::models::{SiiDte, SiiDteEnvelope, SiiDtePayload};

/// Creates an envelope that holds only `dte`. Called inside the transaction that claims it, which
/// also attaches the document.
///
/// # Errors
///
/// Returns the failures of [`create`].
pub(crate) async fn create_exclusive(dte: &SiiDte) -> laravel::Result<SiiDteEnvelope> {
    create_for(dte).await
}

/// Signs and uploads the envelope, now when `sync` is set and on the queue otherwise.
///
/// # Errors
///
/// Returns the failures of [`process_envelope`] or of queueing.
pub(crate) async fn process(
    envelope: SiiDteEnvelope,
    sync: bool,
) -> laravel::Result<SiiDteEnvelope> {
    if sync {
        return Box::pin(process_envelope(envelope.id, ProcessOptions::default())).await;
    }

    dispatch(envelope.id, 0).await?;

    Ok(envelope)
}

/// Creates the pending envelope of the documents like `dte`: its issuer, its family and the SII
/// resolution its payload names, else the one of the issuer resolver.
///
/// # Errors
///
/// Returns [`DteError::MissingIssuer`], [`DteError::MissingSender`] or [`DteError::Envelope`]
/// when the resolution date can't be read, and fails when the row can't be written.
async fn create_for(dte: &SiiDte) -> laravel::Result<SiiDteEnvelope> {
    let stored = SiiDtePayload::query()
        .use_write_connection()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first()
        .await?
        .and_then(|payload| payload.blocks().header_issuer)
        .filter(|issuer| !issuer.resolution_date.is_empty());
    let issuer = match stored {
        Some(issuer) => issuer,
        None => resolved_issuer(dte).await?,
    };
    let resolution_date: Date = issuer.resolution_date.parse().map_err(|_| {
        DteError::Envelope("The issuer resolution date must use YYYY-MM-DD format.".to_owned())
    })?;
    let sender = laravel::resolve::<dyn SenderResolver>()
        .await?
        .sender(dte.issuer.clone())
        .await?
        .ok_or(DteError::MissingSender)?;

    create!(SiiDteEnvelope {
        issuer: dte.issuer.clone(),
        sender,
        kind: if dte.dte_type()?.is_receipt() {
            "boleta"
        } else {
            "dte"
        },
        resolution_date,
        resolution_number: issuer.resolution_number,
        status: EnvelopeStatus::Pending,
    })
    .await
}

/// The issuer the application gives for the document.
///
/// # Errors
///
/// Returns [`DteError::MissingIssuer`] when there is none.
async fn resolved_issuer(dte: &SiiDte) -> laravel::Result<IssuerData> {
    laravel::resolve::<dyn IssuerResolver>()
        .await?
        .issuer(Some(dte.issuer.clone()))
        .await?
        .ok_or_else(|| DteError::MissingIssuer.into())
}

/// Queues the upload of an envelope on the configured queue, after `delay` seconds.
///
/// # Errors
///
/// Fails when the job can't be pushed.
async fn dispatch(envelope_id: i64, delay: u64) -> laravel::Result<()> {
    let config = laravel::config();
    let target = &config.section::<DteConfig>().queue.envelope;
    let mut job = ProcessEnvelope { envelope_id }.dispatch();

    if let Some(connection) = &target.connection {
        job = job.on_connection(connection);
    }
    if let Some(name) = &target.name {
        job = job.on_queue(name);
    }
    if delay > 0 {
        job = job.delay(laravel::time::SignedDuration::from_secs(
            i64::try_from(delay).unwrap_or(i64::MAX),
        ));
    }

    job.await?;

    Ok(())
}
