//! `dte:fetch-mailbox`: processes the unread interchange emails.

use laravel::console::Console;
use laravel::console::clap;

use crate::config::DteConfig;
use crate::contracts::MailboxDriver;
use crate::data::InboundEmailData;
use crate::error::DteError;
use crate::inbound::process_inbound;
use crate::mailbox;

/// Poll configured DTE mailbox for UNREAD messages and process them.
#[derive(clap::Parser)]
#[command(name = "dte:fetch-mailbox")]
pub struct FetchMailbox {
    /// The mailbox driver to use instead of the bound one.
    #[arg(long)]
    driver: Option<String>,
    /// Only process emails from senders containing this text.
    #[arg(long)]
    sender: Option<String>,
}

#[laravel::console::command]
impl FetchMailbox {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        match &self.driver {
            Some(name) => self.poll(mailbox::driver(name)?.as_ref(), console).await,
            None => {
                let driver = laravel::resolve::<dyn MailboxDriver>().await?;

                self.poll(&*driver, console).await
            }
        }
    }
}

impl FetchMailbox {
    /// Processes what `driver` has unread.
    async fn poll(&self, driver: &dyn MailboxDriver, console: &mut Console) -> laravel::Result<()> {
        let config = laravel::config();
        let dim = &config.section::<DteConfig>().dim;
        let only = self.sender.as_ref().map(|text| text.to_ascii_lowercase());
        let (mut processed, mut failed) = (0_u64, 0_u64);

        for email in driver.unread().await? {
            let outcome: laravel::Result<()> = async {
                let asked = only
                    .as_ref()
                    .map(|text| email.sender.to_ascii_lowercase().contains(text));

                // Asking for a sender outranks the deny lists.
                if asked != Some(true)
                    && disallowed(
                        &email.sender,
                        &dim.disallowed_prefixes,
                        &dim.disallowed_domains,
                    )
                {
                    return driver.mark_as_read(&email).await;
                }
                if asked == Some(false) {
                    return Ok(());
                }

                if handle(&email).await? {
                    processed += 1;
                } else {
                    failed += 1;
                }
                driver.mark_as_read(&email).await
            }
            .await;

            if let Err(error) = outcome {
                failed += 1;
                tracing::error!(
                    message_id = %email.message_id,
                    %error,
                    "Failed to process inbound DTE email."
                );
            }
        }

        console.info(format!(
            "Mailbox fetch complete. Processed: {processed}. Failed: {failed}."
        ));

        Ok(())
    }
}

/// Processes one message: `false` when it can never succeed, so it is marked read and must not
/// fill the next batch. A transient failure is returned, to leave the message unread.
async fn handle(email: &InboundEmailData) -> laravel::Result<bool> {
    let Err(error) = process_inbound(email).await else {
        return Ok(true);
    };

    if !matches!(
        error.downcast_ref::<DteError>(),
        Some(
            DteError::Inbound(_)
                | DteError::InvalidXml(_)
                | DteError::InvalidSignature(_)
                | DteError::UnknownDocumentType(_)
        )
    ) {
        return Err(error);
    }

    tracing::error!(message_id = %email.message_id, %error, "Refused an inbound DTE email.");

    Ok(false)
}

/// Whether the address, bare or as `Name <address>`, has a denied prefix or domain.
fn disallowed(sender: &str, prefixes: &str, domains: &str) -> bool {
    let address = sender
        .rsplit_once('<')
        .map_or(sender, |(_, rest)| rest)
        .trim()
        .trim_end_matches('>')
        .to_ascii_lowercase();
    let (prefix, domain) = address.split_once('@').unwrap_or((&address, ""));
    let listed = |list: &str, value: &str| {
        !value.is_empty() && list.split(',').any(|entry| entry.trim() == value)
    };

    listed(prefixes, prefix) || listed(domains, domain)
}
