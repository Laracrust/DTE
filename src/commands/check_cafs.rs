//! `dte:check-cafs`: warns about CAFs running out of folios or close to expiry.

use laravel::console::Console;
use laravel::console::clap;
use laravel::time::civil::Date;

use crate::config::DteConfig;
use crate::events::{CafExpiring, CafNearDepleted};
use crate::models::SiiCaf;

/// Days before expiry that fire [`CafExpiring`].
const EXPIRY_WARNING_DAYS: i64 = 7;

/// Check for active CAFs nearing folio depletion or expiration and dispatch events.
#[derive(clap::Parser)]
#[command(name = "dte:check-cafs")]
pub struct CheckCafs {
    /// The percentage of folios left that counts as near depleted (defaults to the config)
    #[arg(long)]
    threshold: Option<f64>,
}

#[laravel::console::command]
impl CheckCafs {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let threshold = self.threshold.unwrap_or_else(|| {
            let config = laravel::config();

            f64::from(config.section::<DteConfig>().caf.depletion_threshold)
        });
        let today = crate::caf::today()?;
        let mut last_id = 0;

        // Keyset pages of 100, so that listeners may write the rows meanwhile.
        loop {
            let cafs = SiiCaf::query()
                .filter(
                    SiiCaf::id.gt(last_id)
                        & (SiiCaf::expires_on.is_null() | SiiCaf::expires_on.gt(today)),
                )
                .order_by(SiiCaf::id.asc())
                .limit(100)
                .get()
                .await?;
            let Some(last) = cafs.iter().last() else {
                break;
            };
            last_id = last.id;

            for caf in cafs.iter() {
                check(caf, threshold, today).await?;
            }
        }

        console.info("CAF depletion and expiration check completed.");

        Ok(())
    }
}

/// Dispatches the events one CAF deserves.
async fn check(caf: &SiiCaf, threshold: f64, today: Date) -> laravel::Result<()> {
    let total = caf.folio_to - caf.folio_from + 1;
    let remaining = caf.folios().remaining();
    let percentage = f64::from(remaining) / f64::from(total) * 100.0;

    if percentage <= threshold {
        CafNearDepleted {
            caf: caf.clone(),
            remaining_folios: remaining,
            percentage_remaining: percentage,
        }
        .dispatch()
        .await?;
    }

    if let Some(expires_on) = caf.expires_on {
        let days_left = i64::from((expires_on - today).get_days());

        if (0..=EXPIRY_WARNING_DAYS).contains(&days_left) {
            CafExpiring {
                caf: caf.clone(),
                days_left,
            }
            .dispatch()
            .await?;
        }
    }

    Ok(())
}
