//! Text output that matches what libxml writes.

use std::fmt::Write;

use crate::casts::XmlSink;

impl XmlSink for XmlWriter {
    /// Opens the element.
    fn open(&mut self, name: &str) {
        self.start(name);
    }

    /// Closes the innermost element, self-closing when nothing was written into it.
    fn close(&mut self) {
        self.end();
    }

    /// Writes a text element.
    fn element(&mut self, name: &str, text: &str) {
        XmlWriter::element(self, name, text);
    }
}

/// Writes XML the way PHP `XMLWriter` and libxml do, one call per node.
///
/// Characters outside ISO-8859-1 stay as they are;
/// [`to_latin1`](crate::encoding::to_latin1) turns them into references.
///
/// ```
/// use laracrust_dte::xml::XmlWriter;
///
/// let mut writer = XmlWriter::new();
/// writer.start("DTE").attribute("version", "1.0").element("A", "1 < 2").element("B", "").end();
///
/// assert_eq!(writer.finish(), "<DTE version=\"1.0\"><A>1 &lt; 2</A><B/></DTE>");
/// ```
#[derive(Debug, Default)]
pub struct XmlWriter {
    output: String,
    open: Vec<String>,
    in_start_tag: bool,
}

impl XmlWriter {
    /// Creates an empty writer, without a declaration.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes the declaration of SII documents, followed by a line break.
    pub fn declaration(&mut self) -> &mut Self {
        self.raw("<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n")
    }

    /// Opens the element `name`; [`attribute`](Self::attribute) applies to it until content follows.
    pub fn start(&mut self, name: &str) -> &mut Self {
        self.close_start_tag();
        self.output.push('<');
        self.output.push_str(name);
        self.open.push(name.to_owned());
        self.in_start_tag = true;
        self
    }

    /// Adds an attribute to the element just opened; ignored once it has content.
    pub fn attribute(&mut self, name: &str, value: &str) -> &mut Self {
        if self.in_start_tag {
            self.output.push(' ');
            self.output.push_str(name);
            self.output.push_str("=\"");
            escape_attribute(&mut self.output, value);
            self.output.push('"');
        }
        self
    }

    /// Writes escaped text; empty text writes nothing, so the element stays self-closing.
    pub fn text(&mut self, text: &str) -> &mut Self {
        if !text.is_empty() {
            self.close_start_tag();
            escape_text(&mut self.output, text);
        }
        self
    }

    /// Writes a whole element that holds only text.
    pub fn element(&mut self, name: &str, text: &str) -> &mut Self {
        self.start(name).text(text).end()
    }

    /// Writes XML that is already well formed, such as an embedded document.
    pub fn raw(&mut self, xml: &str) -> &mut Self {
        self.close_start_tag();
        self.output.push_str(xml);
        self
    }

    /// Closes the innermost open element; does nothing when none is open.
    pub fn end(&mut self) -> &mut Self {
        if let Some(name) = self.open.pop() {
            if std::mem::take(&mut self.in_start_tag) {
                self.output.push_str("/>");
            } else {
                // Writing to a String cannot fail.
                let _ = write!(self.output, "</{name}>");
            }
        }
        self
    }

    /// Closes every open element and returns the XML.
    #[must_use]
    pub fn finish(mut self) -> String {
        while !self.open.is_empty() {
            self.end();
        }
        self.output
    }

    /// Ends the pending start tag so that content can follow.
    fn close_start_tag(&mut self) {
        if std::mem::take(&mut self.in_start_tag) {
            self.output.push('>');
        }
    }
}

/// Appends text content with the escapes of libxml.
pub(super) fn escape_text(output: &mut String, text: &str) {
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\r' => output.push_str("&#13;"),
            _ => output.push(character),
        }
    }
}

/// Appends an attribute value with the escapes of libxml.
pub(super) fn escape_attribute(output: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\t' => output.push_str("&#9;"),
            '\n' => output.push_str("&#10;"),
            '\r' => output.push_str("&#13;"),
            _ => output.push(character),
        }
    }
}
