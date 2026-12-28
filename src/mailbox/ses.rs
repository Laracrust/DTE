//! Mail that AWS SES stores in an S3 bucket.

use async_trait::async_trait;
use laravel::config::filesystems::S3Disk;
use laravel::storage::{self, Disk};
use laravel::stream::TryStreamExt;
use mail_parser::MessageParser;

use super::{MailParser, Seen, XmlExtractor, unavailable};
use crate::config::DteConfig;
use crate::contracts::MailboxDriver;
use crate::data::InboundEmailData;

/// Reads the messages under `prefix` of the bucket and moves the processed ones to
/// `read_prefix`.
#[derive(Default)]
pub struct SesDriver {
    disk: Option<Disk>,
    seen: Seen,
}

impl SesDriver {
    /// Reads from `disk` instead of the configured bucket.
    #[must_use]
    pub fn on(disk: Disk) -> Self {
        Self {
            disk: Some(disk),
            seen: Seen::default(),
        }
    }

    /// Returns the disk of the configured bucket.
    fn disk(&self) -> laravel::Result<Disk> {
        if let Some(disk) = &self.disk {
            return Ok(disk.clone());
        }

        let config = laravel::config();
        let ses = &config.section::<DteConfig>().mailbox.drivers.aws_ses;

        if ses.bucket.is_empty() {
            return Err(unavailable("The SES mailbox needs a bucket.").into());
        }

        let mut disk = S3Disk::new(ses.bucket.as_str(), ses.region.as_str());

        if let (Some(key), Some(secret)) = (&ses.key, &ses.secret) {
            disk = disk.credentials(key.as_str(), secret.as_str());
        }

        storage::build(disk)
    }
}

#[async_trait]
impl MailboxDriver for SesDriver {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        let disk = self.disk()?;
        let config = laravel::config();
        let mailbox = &config.section::<DteConfig>().mailbox;
        let prefix = mailbox.drivers.aws_ses.prefix.trim_end_matches('/');
        let mut keys = disk.files(prefix);
        let mut emails = Vec::new();

        while emails.len() < mailbox.batch_size as usize
            && let Some(key) = keys.try_next().await?
        {
            // A failed download is retried later and takes no place in the batch.
            let raw = match disk.get(&key).await {
                Ok(raw) => raw,
                Err(error) => {
                    tracing::error!(%error, "Failed to read a stored email.");
                    continue;
                }
            };
            // An object that will never parse is handed over empty, so that it is moved.
            let email = parse(&raw, &key).unwrap_or_else(|error| {
                tracing::error!(%error, "Failed to parse a stored email.");
                InboundEmailData::new(key.as_str(), "", "", "")
            });

            self.seen.insert(&email.message_id, &key);
            emails.push(email);
        }

        Ok(emails)
    }

    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()> {
        let key = self
            .seen
            .get(&email.message_id)
            .ok_or_else(|| unavailable("The message was not fetched by this driver."))?;
        let disk = self.disk()?;
        let config = laravel::config();
        let read = config
            .section::<DteConfig>()
            .mailbox
            .drivers
            .aws_ses
            .read_prefix
            .trim_end_matches('/');
        let name = key.rsplit('/').next().unwrap_or(&key);

        disk.copy(&key, &format!("{read}/{name}")).await?;
        disk.delete(&key).await
    }
}

/// Reads the headers and the XML of a stored message.
fn parse(raw: &[u8], key: &str) -> laravel::Result<InboundEmailData> {
    let message = MessageParser::default()
        .parse(raw)
        .ok_or_else(|| unavailable("The email could not be parsed."))?;
    let sender = message
        .from()
        .and_then(|from| from.first())
        .and_then(|address| address.address())
        .unwrap_or_default()
        .to_owned();

    Ok(InboundEmailData::new(
        message.message_id().unwrap_or(key),
        sender,
        message.subject().unwrap_or_default(),
        XmlExtractor::extract_from_raw(&MailParser, raw)?,
    ))
}
