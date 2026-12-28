//! Drivers that read the exclusive interchange mailbox.
//!
//! Everything read here is written by strangers: XML is size limited, attachment names are never
//! used as paths, and no token reaches a log or an error.

mod extractor;
mod google;
#[cfg(feature = "imap")]
mod imap;
mod microsoft;
#[cfg(any(feature = "imap", feature = "ses"))]
mod parser;
mod resolver;
#[cfg(feature = "ses")]
mod ses;

pub use extractor::XmlExtractor;
pub use google::GoogleDriver;
#[cfg(feature = "imap")]
pub use imap::ImapDriver;
pub use microsoft::MicrosoftDriver;
#[cfg(any(feature = "imap", feature = "ses"))]
pub use parser::MailParser;
pub use resolver::RutEmailResolver;
#[cfg(feature = "ses")]
pub use ses::SesDriver;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use async_trait::async_trait;
use laravel::http::client::{Error as ClientError, Response};

use crate::config::DteConfig;
use crate::contracts::MailboxDriver;
use crate::data::InboundEmailData;
use crate::encoding::from_latin1;
use crate::error::DteError;

/// Largest XML accepted from a message.
pub const MAX_XML_BYTES: usize = 5 * 1024 * 1024;

/// Builds a driver by name: `imap`, `google`, `microsoft` or `aws_ses` (`ses`).
///
/// # Errors
///
/// Returns [`DteError::Mailbox`] for an unknown name or a driver whose feature is off.
pub fn driver(name: &str) -> laravel::Result<Arc<dyn MailboxDriver>> {
    match name {
        "google" => Ok(Arc::new(GoogleDriver::default())),
        "microsoft" => Ok(Arc::new(MicrosoftDriver::default())),
        #[cfg(feature = "imap")]
        "imap" => Ok(Arc::new(ImapDriver::default())),
        #[cfg(not(feature = "imap"))]
        "imap" => Err(unavailable("The IMAP mailbox driver requires the `imap` feature.").into()),
        #[cfg(feature = "ses")]
        "aws_ses" | "ses" => Ok(Arc::new(SesDriver::default())),
        #[cfg(not(feature = "ses"))]
        "aws_ses" | "ses" => {
            Err(unavailable("The AWS SES mailbox driver requires the `ses` feature.").into())
        }
        other => Err(unavailable(&format!("Unknown mailbox driver [{other}].")).into()),
    }
}

/// The default [`MailboxDriver`] binding: the driver `dte.mailbox.default` names.
#[derive(Default)]
pub struct ConfiguredMailbox {
    inner: OnceLock<Arc<dyn MailboxDriver>>,
}

impl ConfiguredMailbox {
    /// Returns the configured driver, building it once so it remembers what it fetched.
    fn configured(&self) -> laravel::Result<Arc<dyn MailboxDriver>> {
        if let Some(found) = self.inner.get() {
            return Ok(found.clone());
        }

        let built = driver(&laravel::config().section::<DteConfig>().mailbox.default)?;

        Ok(self.inner.get_or_init(|| built).clone())
    }
}

#[async_trait]
impl MailboxDriver for ConfiguredMailbox {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        self.configured()?.unread().await
    }

    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()> {
        self.configured()?.mark_as_read(email).await
    }
}

/// Decodes an XML file: ISO-8859-1 when its declaration says so or it is not UTF-8.
pub(crate) fn decode_xml(bytes: &[u8]) -> String {
    let head = from_latin1(&bytes[..bytes.len().min(200)]).to_ascii_uppercase();

    match std::str::from_utf8(bytes) {
        Ok(text) if !head.contains("ISO-8859-1") => text.to_owned(),
        _ => from_latin1(bytes),
    }
}

/// The remote id of each message the driver returned, to mark it later without searching.
#[derive(Default)]
struct Seen(Mutex<HashMap<String, String>>);

impl Seen {
    fn insert(&self, message_id: &str, remote: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(message_id.to_owned(), remote.to_owned());
    }

    fn get(&self, message_id: &str) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(message_id)
            .cloned()
    }
}

fn unavailable(message: &str) -> DteError {
    DteError::Mailbox(message.to_owned())
}

/// Returns a successful response, or an error naming only the step and the status.
fn accepted(step: &str, outcome: Result<Response, ClientError>) -> laravel::Result<Response> {
    // The client error is dropped on purpose: it can quote the URL and headers.
    let response = outcome.map_err(|_| unavailable(&format!("{step}: no response.")))?;

    if !response.successful() {
        return Err(unavailable(&format!(
            "{step} failed with status {}.",
            response.status().as_u16()
        ))
        .into());
    }

    Ok(response)
}
