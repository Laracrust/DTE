use async_trait::async_trait;

use crate::data::{InboundEmailData, MimeMessage};

/// Reads the exclusive interchange mailbox.
#[async_trait]
pub trait MailboxDriver: Send + Sync {
    /// Returns the unread emails that carry XML.
    ///
    /// # Errors
    ///
    /// Returns the failure of reading the mailbox.
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>>;

    /// Marks an email as read, once it was processed.
    ///
    /// # Errors
    ///
    /// Returns the failure of updating the mailbox.
    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()>;
}

/// Parses a raw email.
pub trait MimeMessageParser: Send + Sync {
    /// Returns the parts of the message.
    ///
    /// # Errors
    ///
    /// Returns a failure for a message that cannot be read.
    fn parse(&self, raw: &[u8]) -> laravel::Result<MimeMessage>;
}
