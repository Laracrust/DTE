//! `dte:pack-manual`: packs chosen documents.

use laravel::console::Console;
use laravel::console::clap;

use crate::envelopes::pack_manual;

/// Packs the given DTEs into envelopes, bypassing batch thresholds.
#[derive(clap::Parser)]
#[command(name = "dte:pack-manual")]
pub struct PackManual {
    /// DTE IDs to pack
    #[arg(required = true)]
    ids: Vec<i64>,
    /// Process the envelopes immediately instead of queueing
    #[arg(long)]
    sync: bool,
}

#[laravel::console::command]
impl PackManual {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let envelopes = pack_manual(&self.ids, self.sync).await?;

        if envelopes.is_empty() {
            console.info("No DTEs to pack.");
        } else {
            let keys: Vec<String> = envelopes.iter().map(|e| e.id.to_string()).collect();

            console.info(format!(
                "Packed {} envelope(s): {}",
                envelopes.len(),
                keys.join(", ")
            ));
        }

        Ok(())
    }
}
