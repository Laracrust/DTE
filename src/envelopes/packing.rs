//! Groups compiled documents into envelopes.

use laravel::db;
use laravel::model::update;

use super::{ProcessOptions, create_for, dispatch, process_envelope};
use crate::config::DteConfig;
use crate::enums::DteStatus;
use crate::error::DteError;
use crate::lifecycle;
use crate::models::{SiiDte, SiiDteEnvelope};

/// Packs the documents that wait in the outbox when a group is full or has waited
/// `envelopes.max_holding_minutes`, queues their upload and returns the envelopes made.
///
/// Groups share the issuer and the family: receipts never travel with other documents.
///
/// # Errors
///
/// Returns [`DteError::PackClaim`] when another run took documents first, and the failures of
/// creating an envelope. Envelopes made before the failure stay.
pub async fn pack_ready() -> laravel::Result<Vec<SiiDteEnvelope>> {
    crate::boxed(async move {
        let dtes: Vec<SiiDte> = SiiDte::query()
            .filter(
                SiiDte::status.is_in(DteStatus::awaiting_envelope_values().to_vec())
                    & SiiDte::sii_dte_envelope_id.is_null(),
            )
            .order_by(SiiDte::updated_at)
            .get()
            .await?
            .into_iter()
            .collect();
        let config = laravel::config();
        let holding = config.section::<DteConfig>().envelopes.max_holding_minutes;
        let now = laravel::now().timestamp();
        let mut envelopes = Vec::new();

        for group in group(dtes)? {
            let maximum = maximum(&group)?;
            // The oldest is first. PHP reads a negative number here (Carbon 3) and never fires.
            let waited = group[0]
                .updated_at
                .map_or(0, |at| now.duration_since(at).as_secs().max(0) / 60);

            if group.len() < maximum && waited.unsigned_abs() < holding {
                continue;
            }

            for chunk in group.chunks(maximum) {
                let envelope = create_envelope(chunk).await?;

                dispatch(envelope.id, delay(envelopes.len())).await?;
                envelopes.push(envelope);
            }
        }

        Ok(envelopes)
    })
    .await
}

/// Packs the given documents now, whatever the thresholds, compiling drafts and pending ones
/// first. With `sync` each envelope is uploaded at once, else it is queued.
///
/// # Errors
///
/// Returns [`DteError::Envelope`] for a missing or unpackable document,
/// [`DteError::PackClaim`] when another run took documents first, and the failures of compiling,
/// packing and uploading.
pub async fn pack_manual(ids: &[i64], sync: bool) -> laravel::Result<Vec<SiiDteEnvelope>> {
    crate::boxed(async move {
        let mut wanted = Vec::new();

        for &id in ids {
            if !wanted.contains(&id) {
                wanted.push(id);
            }
        }
        if wanted.is_empty() {
            return Ok(Vec::new());
        }

        let found = fetch(&wanted).await?;
        let missing: Vec<String> = wanted
            .iter()
            .filter(|&&id| found.iter().all(|dte| dte.id != id))
            .map(i64::to_string)
            .collect();

        if !missing.is_empty() {
            return Err(DteError::Envelope(format!(
                "The DTEs [{}] do not exist and cannot be packed.",
                missing.join(", ")
            ))
            .into());
        }

        let unpackable: Vec<String> = found
            .iter()
            .filter(|dte| {
                dte.sii_dte_envelope_id.is_some() || dte.status.is_not_manually_packable()
            })
            .map(|dte| {
                let hint = if dte.sii_dte_envelope_id.is_none() && dte.status == DteStatus::Rejected
                {
                    " (clone it with replicate_for_retry() first)"
                } else {
                    ""
                };

                format!("{}{hint}", describe(dte))
            })
            .collect();

        if !unpackable.is_empty() {
            return Err(DteError::Envelope(format!(
                "Only draft, pending, signed or outbox DTEs without an envelope can be packed \
             manually. Invalid: {}.",
                unpackable.join(", ")
            ))
            .into());
        }

        // Outside any transaction, so that the later claim only ever sees compiled documents.
        for dte in found {
            if dte.status == DteStatus::Draft {
                lifecycle::compile_now(dte).await?;
            }
        }
        for dte in fetch(&wanted).await? {
            if dte.status.is_compilable_for_pack() {
                let compiled = lifecycle::compile(dte).await?;

                if compiled.status.is_not_awaiting_envelope() {
                    return Err(DteError::Envelope(format!(
                        "The DTE [{}] could not be compiled before packing (is [{}]).",
                        compiled.id,
                        compiled.status.value()
                    ))
                    .into());
                }
            }
        }

        let ready = fetch(&wanted).await?;
        let invalid: Vec<String> = ready
            .iter()
            .filter(|dte| {
                dte.sii_dte_envelope_id.is_some() || dte.status.is_not_awaiting_envelope()
            })
            .map(describe)
            .collect();

        if !invalid.is_empty() {
            return Err(DteError::Envelope(format!(
                "Only compiled DTEs without an envelope can be packed. Invalid: {}.",
                invalid.join(", ")
            ))
            .into());
        }

        let mut envelopes = Vec::new();

        for group in group(ready)? {
            for chunk in group.chunks(maximum(&group)?) {
                let envelope = create_envelope(chunk).await?;

                envelopes.push(if sync {
                    process_envelope(envelope.id, ProcessOptions::default()).await?
                } else {
                    dispatch(envelope.id, delay(envelopes.len())).await?;
                    envelope
                });
            }
        }

        Ok(envelopes)
    })
    .await
}

/// The documents with those keys, oldest key first.
async fn fetch(ids: &[i64]) -> laravel::Result<Vec<SiiDte>> {
    Ok(SiiDte::query()
        .use_write_connection()
        .filter(SiiDte::id.is_in(ids.to_vec()))
        .order_by(SiiDte::id)
        .get()
        .await?
        .into_iter()
        .collect())
}

/// Names a document and why it can't be packed.
fn describe(dte: &SiiDte) -> String {
    let label = format!("[{}] is [{}]", dte.id, dte.status.value());

    match dte.sii_dte_envelope_id {
        Some(envelope) => format!("{label} in envelope [{envelope}]"),
        None => label,
    }
}

/// Splits documents by issuer and family, keeping the order of their first appearance.
fn group(dtes: Vec<SiiDte>) -> Result<Vec<Vec<SiiDte>>, DteError> {
    let mut groups: Vec<((u32, bool), Vec<SiiDte>)> = Vec::new();

    for dte in dtes {
        let key = (dte.issuer.num, dte.dte_type()?.is_receipt());

        match groups.iter_mut().find(|(known, _)| *known == key) {
            Some((_, group)) => group.push(dte),
            None => groups.push((key, vec![dte])),
        }
    }

    Ok(groups.into_iter().map(|(_, group)| group).collect())
}

/// Most documents of an envelope for the family of this group.
fn maximum(group: &[SiiDte]) -> Result<usize, DteError> {
    let config = laravel::config();
    let limits = &config.section::<DteConfig>().envelopes.max;
    let maximum = if group[0].dte_type()?.is_receipt() {
        limits.receipts
    } else {
        limits.documents
    };

    if maximum == 0 {
        return Err(DteError::Envelope(
            "The envelope document limit must be a positive integer.".to_owned(),
        ));
    }

    Ok(maximum as usize)
}

/// Seconds to wait before uploading the envelope number `position` of this run.
fn delay(position: usize) -> u64 {
    let config = laravel::config();
    let envelopes = &config.section::<DteConfig>().envelopes;

    envelopes
        .backoff_seconds
        .saturating_mul(position as u64)
        .min(envelopes.max_backoff)
}

/// Creates the envelope of a chunk and claims its documents, all or nothing.
async fn create_envelope(dtes: &[SiiDte]) -> laravel::Result<SiiDteEnvelope> {
    let ids: Vec<i64> = dtes.iter().map(|dte| dte.id).collect();

    db::transaction(async |_| {
        let envelope = create_for(&dtes[0]).await?;
        // Only still-free, still-waiting documents are linked: a concurrent send wins.
        let linked = update!(
            SiiDte::query().filter(
                SiiDte::id.is_in(ids.clone())
                    & SiiDte::sii_dte_envelope_id.is_null()
                    & SiiDte::status.is_in(DteStatus::awaiting_envelope_values().to_vec())
            ) {
                sii_dte_envelope_id: Some(envelope.id),
                status: DteStatus::Packed,
            }
        )
        .await?;

        if linked != ids.len() as u64 {
            return Err(DteError::PackClaim(format!(
                "Only [{linked}] of [{}] DTEs could be linked to envelope [{}].",
                ids.len(),
                envelope.id
            ))
            .into());
        }

        Ok(envelope)
    })
    .await
    .inspect_err(|error| {
        tracing::error!(
            flow = "batch-pack",
            dte_ids = ?ids,
            %error,
            "Batch envelope pack failed, rolling back the batch linkage."
        );
    })
}
