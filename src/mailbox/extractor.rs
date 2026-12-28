use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::{MAX_XML_BYTES, decode_xml};
use crate::contracts::MimeMessageParser;
use crate::data::MimePart;

/// Finds the XML document inside an email.
pub struct XmlExtractor;

impl XmlExtractor {
    /// Reads a raw message: an XML attachment by content type, then by `.xml` name, then XML
    /// inside the text body. Empty when there is none, or it exceeds [`MAX_XML_BYTES`].
    ///
    /// # Errors
    ///
    /// Returns the failure of the parser.
    pub fn extract_from_raw(parser: &dyn MimeMessageParser, raw: &[u8]) -> laravel::Result<String> {
        let message = parser.parse(raw)?;
        let typed =
            |part: &&MimePart| matches!(part.content_type.as_str(), "text/xml" | "application/xml");
        let named = |part: &&MimePart| {
            part.filename
                .as_deref()
                .is_some_and(|name| name.to_ascii_lowercase().ends_with(".xml"))
        };
        let found = message
            .parts
            .iter()
            .filter(typed)
            .chain(message.parts.iter().filter(named))
            .filter_map(|part| part.content.as_deref())
            .filter(|content| content.len() <= MAX_XML_BYTES)
            .map(decode_xml)
            .find(|text| text.contains("<?xml"));

        Ok(found.unwrap_or_else(|| {
            message
                .text_content
                .as_deref()
                .and_then(|text| text.find("<?xml").map(|start| &text[start..]))
                .filter(|xml| xml.len() <= MAX_XML_BYTES)
                .unwrap_or_default()
                .to_owned()
        }))
    }

    /// Reads content that is already decoded: from the XML declaration on, or Base64 of it, else
    /// the body unchanged.
    #[must_use]
    pub fn extract_from_string(body: &str) -> String {
        if let Some(start) = body.find("<?xml") {
            return body[start..].to_owned();
        }

        match STANDARD.decode(body).map(|bytes| decode_xml(&bytes)) {
            Ok(decoded) if decoded.contains("<?xml") => decoded,
            _ => body.to_owned(),
        }
    }
}
