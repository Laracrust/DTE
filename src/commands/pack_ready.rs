//! `dte:pack-ready`: packs the documents that wait in the outbox.

use laravel::console::Console;
use laravel::console::clap;

use crate::envelopes::pack_ready;

/// Packs signed DTEs into envelopes and dispatches processing.
#[derive(clap::Parser)]
#[command(name = "dte:pack-ready")]
pub struct PackReady {}

#[laravel::console::command]
impl PackReady {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        match pack_ready().await?.len() {
            0 => console.info("No signed DTEs available to pack."),
            count => console.info(format!("Packed {count} envelope(s).")),
        }

        Ok(())
    }
}
