//! `dte:reject-phantom-invoices`: claims invoices the RCV lists but that never arrived.

use laravel::console::Console;
use laravel::console::clap;

use crate::claims::DteClaimService;
use crate::enums::InboundDteStatus;
use crate::models::SiiInboundDocument;

/// Days Ley 19.983 gives to claim; past them the invoice is accepted by default.
const LEGAL_CLAIM_DAYS: u64 = 8;

/// Reject PhantomPending invoices nearing the automatic acceptance deadline.
#[derive(clap::Parser)]
#[command(name = "dte:reject-phantom-invoices")]
pub struct RejectPhantomInvoices {
    /// Days since reception before rejecting.
    #[arg(long, default_value_t = 6)]
    days: u16,
}

#[laravel::console::command]
impl RejectPhantomInvoices {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let age = |days: u64| {
            now - laravel::time::SignedDuration::from_secs(
                i64::try_from(days * 86_400).unwrap_or(i64::MAX),
            )
        };
        let threshold = age(self.days.into());
        let documents: Vec<SiiInboundDocument> = SiiInboundDocument::query()
            .filter(SiiInboundDocument::where_status(
                InboundDteStatus::PhantomPending,
            ))
            .get()
            .await?
            .into_iter()
            .collect();
        let (mut found, mut rejected, mut failed) = (0_u64, 0_u64, 0_u64);

        for mut document in documents {
            // The clock runs from SII's reception date, else from when we learnt of it.
            let Some(reception) = document.received_at.or(document.created_at) else {
                continue;
            };

            if reception > threshold {
                continue;
            }
            found += 1;

            if reception < age(LEGAL_CLAIM_DAYS) {
                tracing::warn!(
                    document_id = document.id,
                    "Skipping phantom invoice rejection: past the 8-day legal claim window."
                );
                continue;
            }

            // A claim made by hand meanwhile wins: the service aborts this one.
            match DteClaimService.reject(&mut document).await {
                Ok(()) => rejected += 1,
                Err(error) => {
                    failed += 1;
                    tracing::error!(
                        document_id = document.id,
                        %error,
                        "Failed to reject phantom invoice."
                    );
                }
            }
        }

        if found == 0 {
            console.info("No expiring phantom invoices found.");
        } else {
            console.info(format!(
                "Rejected {rejected} phantom invoices. Failed: {failed}."
            ));
        }

        Ok(())
    }
}
