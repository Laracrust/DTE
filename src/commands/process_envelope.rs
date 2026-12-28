//! `dte:process-envelope`: signs and uploads one envelope.

use laravel::console::Console;
use laravel::console::clap;

use crate::envelopes::{ProcessOptions, process_envelope};

/// Process an envelope, signs it, and send it to the SII.
#[derive(clap::Parser)]
#[command(name = "dte:process-envelope")]
pub struct ProcessEnvelopeCommand {
    /// Key of the envelope
    envelope_id: i64,
    /// Reclaim envelopes stuck mid-send back to pending
    #[arg(long)]
    reclaim_stale: bool,
}

#[laravel::console::command]
impl ProcessEnvelopeCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let options = ProcessOptions {
            reclaim_stale: self.reclaim_stale,
        };
        let envelope = process_envelope(self.envelope_id, options).await?;

        console.info(format!(
            "Envelope [{}] processed and sent with Track ID: {}",
            envelope.id,
            envelope.track_id.unwrap_or_default()
        ));

        Ok(())
    }
}
