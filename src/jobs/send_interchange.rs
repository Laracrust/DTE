//! Mails each receiver the envelope with its documents.

use std::collections::BTreeMap;

use laravel::mail;
use laravel::queue::{Queueable, job};

use crate::config::DteConfig;
use crate::enums::DteStatus;
use crate::envelopes::assemble_for_sharing;
use crate::mail::InterchangeEnvelopeMail;
use crate::mailbox::RutEmailResolver;
use crate::models::{SiiDte, SiiDteEnvelope};

/// Sends every receiver of an accepted envelope, except those of receipts, its own `EnvioDTE`.
/// Receivers without a known interchange address are skipped with a warning.
#[derive(Queueable)]
pub struct SendInterchangeEnvelope {
    /// Key of the envelope.
    pub envelope_id: i64,
}

#[job(
    tries = 3,
    backoff = [60.seconds(), 2.minutes(), 5.minutes()],
    timeout = 2.minutes()
)]
impl SendInterchangeEnvelope {
    // shortcut: a retry mails again the receivers that already got it, record them if it matters.
    async fn handle(self) -> laravel::Result<()> {
        let envelope = SiiDteEnvelope::query()
            .use_write_connection()
            .find_or_fail(self.envelope_id)
            .await?;
        let receivers: BTreeMap<_, _> = SiiDte::query()
            .use_write_connection()
            .filter(SiiDte::sii_dte_envelope_id.eq(envelope.id))
            .get()
            .await?
            .into_iter()
            .filter(|dte: &SiiDte| {
                dte.dte_type().is_ok_and(|kind| !kind.is_receipt())
                    && !matches!(dte.status, DteStatus::Rejected | DteStatus::Annulled)
            })
            .map(|dte| (dte.receiver.num, dte.receiver))
            .collect();
        let config = laravel::config();
        let mailer = &config.section::<DteConfig>().dim.mailer;

        for receiver in receivers.into_values() {
            let Some(email) = RutEmailResolver.resolve(&receiver).await? else {
                tracing::warn!(
                    receiver = %receiver.format_basic(),
                    "Skipped interchange envelope dispatch: no DIM email resolved."
                );
                continue;
            };
            let message = InterchangeEnvelopeMail {
                xml: assemble_for_sharing(&envelope, &receiver).await?,
                subject: format!(
                    "Env\u{ed}o DTE - {} a {}",
                    envelope.issuer.format_basic(),
                    receiver.format_basic()
                ),
            };

            match mailer {
                Some(name) => mail::mailer(name.clone()).to(&email).send(message).await?,
                None => mail::to(&email).send(message).await?,
            };
        }

        Ok(())
    }
}
