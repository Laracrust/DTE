//! Copying a document to try again with a new folio.

use laravel::db;
use laravel::model::create;

use super::SiiDte;
use crate::enums::DteStatus;
use crate::models::SiiDtePayload;

impl SiiDte {
    /// Saves a draft copy, with a copy of the payload, without folio, CAF, envelope, outcome or
    /// retries. Both rows are written or neither.
    ///
    /// # Errors
    ///
    /// Fails when the rows can't be written.
    pub async fn replicate_for_retry(&self) -> laravel::Result<SiiDte> {
        let result = db::transaction(async |_| {
            let mut copy = create!(SiiDte {
                status: DteStatus::Draft,
                ..self
                    .replicate()
                    .except((SiiDte::sii_caf_id, SiiDte::sii_dte_envelope_id))
                    .except((
                        SiiDte::folio,
                        SiiDte::status,
                        SiiDte::repairs,
                        SiiDte::pack_retries
                    ))
                    .except((
                        SiiDte::acknowledged_at,
                        SiiDte::accepted_at,
                        SiiDte::rejected_at
                    ))
            })
            .await?;

            if let Some(payload) = self.stored_payload().await? {
                create!(SiiDtePayload {
                    sii_dte_id: copy.id,
                    ..payload.replicate().except([SiiDtePayload::sii_dte_id])
                })
                .await?;
            }

            copy.load(SiiDte::payload).await?;

            Ok(copy)
        })
        .await;

        if let Err(failed) = &result {
            tracing::error!(
                flow = "dte-replication",
                original_id = self.id,
                error = %failed,
                "DTE replication failed, rolling back the cloned draft."
            );
        }

        result
    }
}
