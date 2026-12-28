/// An interchange email that carries an XML attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundEmailData {
    /// Id of the message in its mailbox.
    pub message_id: String,
    /// Sender address.
    pub sender: String,
    /// Subject line.
    pub subject: String,
    /// The attached XML.
    pub xml_attachment: String,
}

impl InboundEmailData {
    /// Creates an inbound email.
    #[must_use]
    pub fn new(
        message_id: impl Into<String>,
        sender: impl Into<String>,
        subject: impl Into<String>,
        xml_attachment: impl Into<String>,
    ) -> Self {
        Self {
            message_id: message_id.into(),
            sender: sender.into(),
            subject: subject.into(),
            xml_attachment: xml_attachment.into(),
        }
    }
}

/// One part of a parsed email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MimePart {
    /// MIME type of the part.
    pub content_type: String,
    /// File name of an attachment.
    pub filename: Option<String>,
    /// Decoded bytes.
    pub content: Option<Vec<u8>>,
}

/// A parsed email.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MimeMessage {
    /// Its parts.
    pub parts: Vec<MimePart>,
    /// Its plain text body.
    pub text_content: Option<String>,
}
