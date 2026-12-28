//! Conversions between the UTF-8 text the package stores and the ISO-8859-1 bytes SII reads.

use std::fmt::Write;

use laravel::time::civil::DateTime;

/// Encodes text as ISO-8859-1 bytes.
///
/// A character outside ISO-8859-1 becomes a decimal character reference such as `&#8364;`, as
/// libxml writes it.
#[must_use]
pub fn to_latin1(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());

    for character in text.chars() {
        match u8::try_from(character) {
            Ok(byte) => bytes.push(byte),
            Err(_) => {
                let mut reference = String::new();
                // Writing to a String cannot fail.
                let _ = write!(reference, "&#{};", u32::from(character));
                bytes.extend_from_slice(reference.as_bytes());
            }
        }
    }

    bytes
}

/// Decodes ISO-8859-1 bytes, where every byte is the code point of its character.
#[must_use]
pub fn from_latin1(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

/// Formats a moment the way SII stamps it, such as `2026-12-28T14:30:00`.
#[must_use]
pub fn format_sii_timestamp(moment: DateTime) -> String {
    moment.strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_keeps_its_range_and_references_the_rest() {
        let bytes = to_latin1("Ni\u{f1}o \u{20ac}");

        assert_eq!(bytes, b"Ni\xf1o &#8364;");
        assert_eq!(from_latin1(&bytes), "Ni\u{f1}o &#8364;");
    }

    #[test]
    fn a_timestamp_has_no_zone_or_fraction() {
        let moment = "2026-12-28 14:30:05.5".parse().unwrap();

        assert_eq!(format_sii_timestamp(moment), "2026-12-28T14:30:05");
    }
}
