//! Upload of an envelope on the queue.

use laravel::queue::{Queueable, job};

use crate::envelopes::{ProcessOptions, process_envelope};

/// Assembles and uploads an envelope: see [`process_envelope`].
#[derive(Queueable)]
pub struct ProcessEnvelope {
    /// Key of the envelope.
    pub envelope_id: i64,
}

#[job]
impl ProcessEnvelope {
    async fn handle(self) -> laravel::Result<()> {
        process_envelope(self.envelope_id, ProcessOptions::default()).await?;

        Ok(())
    }
}
