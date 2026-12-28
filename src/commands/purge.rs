//! `dte:purge`: empties the package's tables.

use laravel::console::Console;
use laravel::console::clap;
use laravel::db;

use crate::config::DteConfig;
use crate::enums::DteEnvironment;
use crate::error::DteError;

/// Children first, so that no foreign key is broken. Books are kept,
/// as PHP keeps them.
const TABLES: &[&str] = &[
    "sii_aec_cessions",
    "sii_inbound_document_payloads",
    "sii_inbound_documents",
    "sii_interchange_logs",
    "sii_dte_envelope_payloads",
    "sii_dte_references",
    "sii_dte_payloads",
    "sii_dtes",
    "sii_dte_envelopes",
    "sii_cafs",
];

/// Delete all DTE-related database records (documents, envelopes, interchanges, CAFs).
#[derive(clap::Parser)]
#[command(name = "dte:purge")]
pub struct PurgeCommand {
    /// Purge without confirmation
    #[arg(long)]
    force: bool,
}

#[laravel::console::command]
impl PurgeCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let config = laravel::config();
        let name = config.section::<DteConfig>().environment.as_deref();
        let environment = DteEnvironment::resolve(name, &config.app.env);

        if environment.is_not_allowed_on_certification() {
            return Err(DteError::PurgeRefused(environment.value()).into());
        }

        if !self.force
            && !console
                .confirm("This wipes all documents, envelopes, interchanges, and CAFs. Continue?")
                .await?
        {
            return Ok(());
        }

        // Deletes, not truncates: MySQL commits on `TRUNCATE`, which breaks an open transaction
        // (such as the one around every database test) and leaves a failed purge half done.
        db::transaction(async |_| {
            for table in TABLES {
                db::table(*table).delete().await?;
            }

            Ok(())
        })
        .await?;

        console.info("All DTE records purged.");

        Ok(())
    }
}
