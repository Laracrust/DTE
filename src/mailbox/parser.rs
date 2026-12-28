use mail_parser::MessageParser;

use super::unavailable;
use crate::contracts::MimeMessageParser;
use crate::data::{MimeMessage, MimePart};

/// The default [`MimeMessageParser`]. Parts keep their bytes: only the transfer encoding is
/// undone, so a signed ISO-8859-1 file is not converted.
pub struct MailParser;

impl MimeMessageParser for MailParser {
    fn parse(&self, raw: &[u8]) -> laravel::Result<MimeMessage> {
        let message = MessageParser::default()
            .parse(raw)
            .ok_or_else(|| unavailable("The email could not be parsed."))?;
        let parts = message
            .parts()
            .filter_map(|part| {
                let content_type = part.content_type()?;

                if content_type.ctype().eq_ignore_ascii_case("multipart") {
                    return None;
                }

                Some(MimePart {
                    content_type: format!(
                        "{}/{}",
                        content_type.ctype(),
                        content_type.subtype().unwrap_or_default()
                    )
                    .to_ascii_lowercase(),
                    filename: part.attachment_name().map(str::to_owned),
                    content: Some(part.encoding().decode(part.raw_body()).into_owned()),
                })
            })
            .collect();

        Ok(MimeMessage {
            parts,
            text_content: message.body_text(0).map(|text| text.into_owned()),
        })
    }
}
