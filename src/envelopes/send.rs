//! Uploads an envelope once, and frees its documents when that fails.

use laravel::db::{self, Json};
use laravel::model::update;
use laravel::time::ToSpan;

use super::assemble;
use crate::config::DteConfig;
use crate::enums::{DteStatus, EnvelopeStatus};
use crate::error::DteError;
use crate::events::{EnvelopeSending, EnvelopeSent};
use crate::gateways::{BoletaRestGateway, UploadGateway};
use crate::models::{DteFailure, SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload};

/// Minutes after which an unfinished step is taken as crashed.
const STALE_MINUTES: i64 = 30;

/// How [`process_envelope`] runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessOptions {
    /// First [reclaim](reclaim_stale) what a crashed worker left behind.
    pub reclaim_stale: bool,
}

/// Assembles (unless already signed) and uploads an envelope, then marks it `uploaded` and its
/// documents `sent`.
///
/// `sending` is stored before the upload starts, so a repeated run never uploads twice. A failed
/// upload marks the envelope `failed` and returns its documents to the outbox, or to draft once
/// they used all their retries. A failure before the upload leaves the envelope as it was.
///
/// # Errors
///
/// Returns [`DteError::Envelope`] for an envelope that is not pending or signed, and the failures
/// of assembly and upload.
pub async fn process_envelope(id: i64, options: ProcessOptions) -> laravel::Result<SiiDteEnvelope> {
    crate::boxed(async move {
        if options.reclaim_stale {
            reclaim_stale().await?;
        }

        let source = fresh(id).await?;
        let was_signed = source.status == EnvelopeStatus::Signed;
        let claimed = Box::pin(claim(id)).await?;

        if claimed < 1 {
            return Err(DteError::Envelope(format!(
                "The envelope [{id}] is [{}] and cannot be processed twice.",
                source.status.value()
            ))
            .into());
        }

        // Boxed, as the other large futures on this path: a debug build would overflow small stacks.
        let (mut envelope, xml) = match Box::pin(prepare(id, was_signed)).await {
            Ok(prepared) => prepared,
            Err(error) => {
                // Nothing reached SII, so a retry may run again.
                update!(
                    SiiDteEnvelope::query().filter(
                        SiiDteEnvelope::id.eq(id)
                            & SiiDteEnvelope::status.is_in(vec![
                                EnvelopeStatus::Assembling,
                                EnvelopeStatus::Sending
                            ])
                    ) {
                        status: source.status,
                    }
                )
                .await?;

                return Err(error);
            }
        };

        let uploaded = Box::pin(upload(envelope.clone(), xml)).await;
        let track_id = match uploaded {
            Ok(track_id) => track_id,
            Err(error) => {
                update!(envelope {
                    status: EnvelopeStatus::Failed
                })
                .await?;
                Box::pin(release_or_fail(id, &error)).await?;

                return Err(error);
            }
        };
        let now = laravel::now().timestamp();

        update!(envelope {
            track_id: Some(track_id),
            status: EnvelopeStatus::Uploaded,
            poll_at: Some(now),
            uploaded_at: Some(now),
        })
        .await?;

        update!(
            SiiDte::query().filter(
                SiiDte::sii_dte_envelope_id.eq(id) & SiiDte::where_status(DteStatus::Packed)
            ) {
                status: DteStatus::Sent,
            }
        )
        .await?;

        EnvelopeSent {
            envelope: envelope.clone(),
        }
        .dispatch()
        .await?;

        Ok(envelope)
    })
    .await
}

/// Takes a pending or signed envelope for this run; returns how many rows it took.
async fn claim(id: i64) -> laravel::Result<u64> {
    update!(
        SiiDteEnvelope::query().filter(
            SiiDteEnvelope::id.eq(id)
                & SiiDteEnvelope::status
                    .is_in(vec![EnvelopeStatus::Pending, EnvelopeStatus::Signed])
        ) {
            status: EnvelopeStatus::Assembling,
        }
    )
    .await
}

/// Assembles the claimed envelope (unless already signed) and leaves it `sending`.
async fn prepare(id: i64, was_signed: bool) -> laravel::Result<(SiiDteEnvelope, String)> {
    let mut envelope = fresh(id).await?;
    let stored = payload_xml(id).await?.filter(|_| was_signed);
    let xml = match stored.filter(|xml| !xml.trim().is_empty()) {
        Some(xml) => xml,
        None => {
            Box::pin(assemble(&mut envelope)).await?;
            payload_xml(id).await?.ok_or(DteError::MissingXml)?
        }
    };

    // Persisted first: a crash during the upload leaves `sending` behind.
    update!(envelope {
        status: EnvelopeStatus::Sending
    })
    .await?;

    EnvelopeSending {
        envelope: envelope.clone(),
    }
    .dispatch()
    .await?;

    Ok((envelope, xml))
}

/// Puts envelopes stuck `assembling` or `sending` back to pending, and documents stuck
/// `building` or `signing` back to draft, after 30 minutes. Returns how many of each.
///
/// A `sending` envelope may or may not have reached SII, and is uploaded again.
///
/// # Errors
///
/// Fails when a row can't be written.
pub async fn reclaim_stale() -> laravel::Result<(u64, usize)> {
    let cutoff = laravel::now().timestamp() - STALE_MINUTES.minutes();
    let envelopes = update!(
        SiiDteEnvelope::query().filter(
            SiiDteEnvelope::status.is_in(vec![
                EnvelopeStatus::Assembling,
                EnvelopeStatus::Sending
            ]) & SiiDteEnvelope::updated_at.le(cutoff)
        ) {
            status: EnvelopeStatus::Pending,
        }
    )
    .await?;
    let stale: Vec<SiiDte> = SiiDte::query()
        .filter(
            SiiDte::status.is_in(vec![DteStatus::Building, DteStatus::Signing])
                & SiiDte::updated_at.le(cutoff),
        )
        .get()
        .await?
        .into_iter()
        .collect();
    let message =
        format!("Compilation did not finish within [{STALE_MINUTES}] minutes; reclaimed.");

    for dte in &stale {
        dte.fail_to_draft("stale", None, &message).await?;
    }

    Ok((envelopes, stale.len()))
}

/// Uploads with the gateway of the envelope's family.
async fn upload(envelope: SiiDteEnvelope, xml: String) -> laravel::Result<String> {
    if envelope.is_receipt() {
        BoletaRestGateway.upload(&envelope, &xml).await
    } else {
        UploadGateway.upload(&envelope, &xml).await
    }
}

/// The stored envelope, read from the write connection.
async fn fresh(id: i64) -> laravel::Result<SiiDteEnvelope> {
    SiiDteEnvelope::query()
        .use_write_connection()
        .find_or_fail(id)
        .await
}

/// The signed XML stored for an envelope.
async fn payload_xml(id: i64) -> laravel::Result<Option<String>> {
    Ok(SiiDteEnvelopePayload::query()
        .use_write_connection()
        .filter(SiiDteEnvelopePayload::sii_dte_envelope_id.eq(id))
        .first()
        .await?
        .map(|payload| payload.xml))
}

/// Returns the documents to the outbox after a failed upload, or to draft when out of retries.
async fn release_or_fail(id: i64, error: &laravel::Error) -> laravel::Result<()> {
    crate::boxed(async move {
        let maximum = laravel::config()
            .section::<DteConfig>()
            .envelopes
            .max_retries;
        let kind = error.downcast_ref::<DteError>().map(|error| {
            let debug = format!("{error:?}");
            debug
                .split(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap_or_default()
                .to_owned()
        });
        let dtes: Vec<SiiDte> = SiiDte::query()
            .use_write_connection()
            .filter(SiiDte::sii_dte_envelope_id.eq(id))
            .get()
            .await?
            .into_iter()
            .collect();
        let (exhausted, retryable): (Vec<SiiDte>, Vec<SiiDte>) = dtes
            .into_iter()
            .partition(|dte| u32::from(dte.pack_retries) + 1 >= maximum);
        let failure = DteFailure {
            stage: "upload".to_owned(),
            exception: kind.clone(),
            error: error.to_string(),
        };

        db::transaction(async |_| {
            for dte in &retryable {
                let mut dte = dte.clone();

                update!(dte {
                    pack_retries: dte.pack_retries.saturating_add(1),
                    sii_dte_envelope_id: None::<i64>,
                    status: DteStatus::Outbox,
                    failure: Some(Json(failure.clone())),
                })
                .await?;
            }

            Ok(())
        })
        .await?;

        for dte in &exhausted {
            dte.fail_to_draft("upload", kind.as_deref(), &error.to_string())
                .await?;
        }

        Ok(())
    })
    .await
}
