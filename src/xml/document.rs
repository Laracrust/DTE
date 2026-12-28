//! A parsed XML document: parsing, search, canonicalization and libxml-style output.

use std::convert::Infallible;
use std::fmt::Write;

pub use uppsala::NodeId;
use uppsala::{C14nStreamOptions, Document, NodeKindTag, Parser};

use super::writer::{escape_attribute, escape_text};
use crate::encoding::{from_latin1, to_latin1};
use crate::error::DteError;

/// Deepest nesting accepted; SII documents stay below twenty levels.
const MAX_DEPTH: u32 = 64;

/// Limits of XML written by strangers. The parser compares attributes and namespace declarations
/// one by one, so their number decides its cost; SII documents stay far below each limit.
const MAX_TAG_BYTES: usize = 4096;
const MAX_TAG_ATTRIBUTES: usize = 32;
const MAX_NAMESPACES_IN_SCOPE: usize = 32;
const MAX_ELEMENTS: usize = 300_000;

/// A parsed XML document that remembers its declaration.
///
/// Parsing refuses DTDs and very deep input, so it is safe for XML received from outside.
#[derive(Debug)]
pub struct XmlDocument {
    pub(super) tree: Document<'static>,
    version: String,
    encoding: Option<String>,
}

impl XmlDocument {
    /// Parses XML held as text, such as a stored document that declares ISO-8859-1.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] for malformed input, a DTD or too deep nesting.
    pub fn parse(xml: &str) -> Result<Self, DteError> {
        let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
        let (declaration, body) = split_declaration(xml);

        let tree = Parser::new()
            .with_forbid_dtd(true)
            .with_max_depth(MAX_DEPTH)
            .parse(body)
            .map_err(|error| DteError::InvalidXml(error.to_string()))?
            .into_static();

        Ok(Self {
            tree,
            version: pseudo_attribute(declaration, "version").unwrap_or_else(|| "1.0".to_owned()),
            encoding: pseudo_attribute(declaration, "encoding"),
        })
    }

    /// Parses XML written by a stranger: [`parse`](Self::parse) after a linear check of the size
    /// of each start tag, its attributes, the namespaces in scope and the number of elements.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] for input above a limit, and what `parse` rejects.
    pub fn parse_external(xml: &str) -> Result<Self, DteError> {
        check_limits(xml)?;
        Self::parse(xml)
    }

    /// Parses the bytes of a file, decoding the ISO-8859-1 or UTF-8 its declaration names.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] for another encoding, bytes that are not valid UTF-8, or
    /// what [`parse`](Self::parse) rejects.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, DteError> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let head_end = bytes.iter().position(|&byte| byte == b'>').unwrap_or(0);
        let head = from_latin1(&bytes[..head_end]);
        let encoding = pseudo_attribute(&head, "encoding").map(|name| name.to_ascii_uppercase());

        match encoding.as_deref() {
            Some("ISO-8859-1") => Self::parse(&from_latin1(bytes)),
            None | Some("UTF-8") => Self::parse(
                std::str::from_utf8(bytes)
                    .map_err(|_| DteError::InvalidXml("the bytes are not UTF-8".to_owned()))?,
            ),
            Some(other) => Err(DteError::InvalidXml(format!(
                "unsupported encoding {other}"
            ))),
        }
    }

    /// Returns the root element.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] when the document has none.
    pub fn root_element(&self) -> Result<NodeId, DteError> {
        self.tree
            .document_element()
            .ok_or_else(|| DteError::InvalidXml("the document has no root element".to_owned()))
    }

    /// Returns the only element whose `ID` attribute equals `id`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] when no element or more than one has it.
    pub fn find_by_id(&self, id: &str) -> Result<NodeId, DteError> {
        let mut matches = self
            .elements()
            .into_iter()
            .filter(|&node| self.attribute(node, "ID") == Some(id));

        match (matches.next(), matches.next()) {
            (Some(node), None) => Ok(node),
            (None, _) => Err(DteError::InvalidXml(format!(
                "no element has the ID '{id}'"
            ))),
            _ => Err(DteError::InvalidXml(format!(
                "more than one element has the ID '{id}'"
            ))),
        }
    }

    /// Returns every element with the local name `name`, in document order.
    #[must_use]
    pub fn find_by_name(&self, name: &str) -> Vec<NodeId> {
        self.elements()
            .into_iter()
            .filter(|&node| self.name(node) == Some(name))
            .collect()
    }

    /// Returns every element of the document, in document order.
    #[must_use]
    pub fn elements(&self) -> Vec<NodeId> {
        let mut found = Vec::new();
        // An explicit stack; children are pushed backwards so that they pop in document order.
        let mut pending = vec![self.tree.root()];

        while let Some(node) = pending.pop() {
            if self.is_element(node) {
                found.push(node);
            }
            pending.extend(self.tree.children(node).into_iter().rev());
        }

        found
    }

    /// Returns the child elements of `node`.
    #[must_use]
    pub fn child_elements(&self, node: NodeId) -> Vec<NodeId> {
        let mut children = self.tree.children(node);
        children.retain(|&child| self.is_element(child));
        children
    }

    /// Returns the child elements of `node` with the local name `name`.
    #[must_use]
    pub fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        let mut children = self.child_elements(node);
        children.retain(|&child| self.name(child) == Some(name));
        children
    }

    /// Returns the local name of an element, or `None` for other nodes.
    #[must_use]
    pub fn name(&self, node: NodeId) -> Option<&str> {
        self.tree.element_qname_parts(node).map(|(_, _, name)| name)
    }

    /// Returns the namespace of an element.
    #[must_use]
    pub fn namespace(&self, node: NodeId) -> Option<&str> {
        self.tree
            .element_qname_parts(node)
            .and_then(|(namespace, _, _)| namespace)
    }

    /// Returns the parent of a node.
    #[must_use]
    pub fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.tree.parent(node)
    }

    /// Returns the value of an attribute without a prefix.
    #[must_use]
    pub fn attribute(&self, node: NodeId, name: &str) -> Option<&str> {
        let mut value = None;
        self.tree
            .for_each_attribute_full(node, |_, prefix, local, found| {
                if prefix.is_none_or(str::is_empty) && local == name {
                    value = Some(found);
                }
            });
        value
    }

    /// Returns the text of a node and everything inside it.
    #[must_use]
    pub fn text(&self, node: NodeId) -> String {
        let mut text = String::new();
        let mut pending = vec![node];

        while let Some(node) = pending.pop() {
            text.push_str(self.tree.text_content(node).unwrap_or(""));
            pending.extend(self.tree.children(node).into_iter().rev());
        }

        text
    }

    /// Appends a copy of `node` from `source` as the last child of `parent`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] when either node cannot take part.
    pub fn import(
        &mut self,
        parent: NodeId,
        source: &XmlDocument,
        node: NodeId,
    ) -> Result<NodeId, DteError> {
        self.tree
            .import_subtree_with_ns(&source.tree, node, false, Some(parent))
            .ok_or_else(|| DteError::InvalidXml("the node cannot be imported".to_owned()))
    }

    /// Appends a text node to `parent`.
    pub(super) fn append_text(&mut self, parent: NodeId, text: String) {
        let node = self.tree.create_text(text);
        self.tree.append_child(parent, node);
    }

    /// Canonicalizes `node` where it stands (inclusive C14N without comments), with the
    /// namespaces its ancestors declare.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] when the node cannot be canonicalized.
    pub fn canonicalize(&self, node: NodeId) -> Result<Vec<u8>, DteError> {
        let (mut subtree, copy) = self
            .tree
            .clone_subtree_as_document(node, true)
            .ok_or_else(|| DteError::InvalidXml("the node cannot be canonicalized".to_owned()))?;

        if subtree.document_element().is_none() {
            let root = subtree.root();
            subtree.append_child(root, copy);
        }

        canonical(&subtree, None)
    }

    /// Canonicalizes the whole document, leaving `skip` out, as an enveloped signature needs.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidXml`] when the document cannot be canonicalized.
    pub fn canonicalize_document(&self, skip: Option<NodeId>) -> Result<Vec<u8>, DteError> {
        canonical(&self.tree, skip)
    }

    /// Writes the document as libxml does, with its declaration and a final line break.
    ///
    /// A document that declares ISO-8859-1 writes other characters as references; turn the text
    /// into bytes with [`to_bytes`](Self::to_bytes).
    #[must_use]
    pub fn to_xml(&self) -> String {
        let mut output = format!("<?xml version=\"{}\"", self.version);

        if let Some(encoding) = &self.encoding {
            // Writing to a String cannot fail.
            let _ = write!(output, " encoding=\"{encoding}\"");
        }
        output.push_str("?>\n");

        for node in self.tree.children(self.tree.root()) {
            if self.tree.node_kind_tag_of(node) != Some(NodeKindTag::Text) {
                self.write_node(&mut output, node);
                output.push('\n');
            }
        }

        if self.is_latin1() {
            from_latin1(&to_latin1(&output))
        } else {
            output
        }
    }

    /// Returns the bytes of [`to_xml`](Self::to_xml) in the declared encoding.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let xml = self.to_xml();

        if self.is_latin1() {
            to_latin1(&xml)
        } else {
            xml.into_bytes()
        }
    }

    /// Writes one element and its content, without declaration or line break.
    #[must_use]
    pub fn node_to_xml(&self, node: NodeId) -> String {
        let mut output = String::new();
        self.write_node(&mut output, node);
        output
    }

    /// Returns whether the declaration names ISO-8859-1.
    fn is_latin1(&self) -> bool {
        self.encoding
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case("ISO-8859-1"))
    }

    /// Returns whether the node is an element.
    fn is_element(&self, node: NodeId) -> bool {
        self.tree.node_kind_tag_of(node) == Some(NodeKindTag::Element)
    }

    /// Appends a node in libxml's form: namespace declarations before attributes, and `<a/>` for
    /// an element without children.
    fn write_node(&self, output: &mut String, node: NodeId) {
        match self.tree.node_kind_tag_of(node) {
            Some(NodeKindTag::Element) => {
                let Some((_, prefix, local)) = self.tree.element_qname_parts(node) else {
                    return;
                };
                let name = qualified(prefix, local);
                output.push('<');
                output.push_str(&name);
                self.tree.for_each_ns_decl(node, |prefix, uri| {
                    output.push_str(" xmlns");
                    if !prefix.is_empty() {
                        output.push(':');
                        output.push_str(prefix);
                    }
                    output.push_str("=\"");
                    escape_attribute(output, uri);
                    output.push('"');
                });
                self.tree
                    .for_each_attribute_full(node, |_, prefix, local, value| {
                        output.push(' ');
                        output.push_str(&qualified(prefix, local));
                        output.push_str("=\"");
                        escape_attribute(output, value);
                        output.push('"');
                    });

                let children = self.tree.children(node);

                if children.is_empty() {
                    output.push_str("/>");
                    return;
                }

                output.push('>');
                for child in children {
                    self.write_node(output, child);
                }
                output.push_str("</");
                output.push_str(&name);
                output.push('>');
            }
            Some(NodeKindTag::Text) => {
                escape_text(output, self.tree.text_content(node).unwrap_or(""));
            }
            Some(NodeKindTag::CData) => {
                output.push_str("<![CDATA[");
                output.push_str(self.tree.text_content(node).unwrap_or(""));
                output.push_str("]]>");
            }
            Some(NodeKindTag::Comment) => {
                output.push_str("<!--");
                output.push_str(self.tree.comment_text(node).unwrap_or(""));
                output.push_str("-->");
            }
            Some(NodeKindTag::ProcessingInstruction) => {
                if let Some((target, data)) = self.tree.pi_parts(node) {
                    output.push_str("<?");
                    output.push_str(target);
                    if let Some(data) = data {
                        output.push(' ');
                        output.push_str(data);
                    }
                    output.push_str("?>");
                }
            }
            _ => {}
        }
    }
}

/// Refuses input above the limits, reading it once. Malformed input is left to the parser.
fn check_limits(xml: &str) -> Result<(), DteError> {
    let over = |what: &str| DteError::InvalidXml(format!("above the limit of {what}"));
    // The namespace declarations of each open element.
    let mut open: Vec<usize> = Vec::new();
    let (mut at, mut elements, mut in_scope) = (0, 0, 0);

    while let Some(found) = xml[at..].find('<') {
        at += found;
        let rest = &xml[at..];
        // Comments, CDATA and instructions may hold `<`: jump over them.
        let opaque = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(start, _)| rest.starts_with(start));

        if let Some((start, end)) = opaque {
            at += rest[start.len()..]
                .find(end)
                .map_or(rest.len(), |found| start.len() + found + end.len());
        } else if rest.starts_with("</") {
            in_scope -= open.pop().unwrap_or(0);
            at += 2;
        } else if rest.starts_with("<!") {
            // A DTD, which the parser refuses.
            at += 2;
        } else {
            let tag = rest.as_bytes();
            let (mut quote, mut attributes, mut namespaces, mut end) = (None, 0, 0, None);

            // Only what stands outside quotes counts: `=` per attribute, ` xmlns` per namespace.
            for (index, &byte) in tag.iter().enumerate().take(MAX_TAG_BYTES) {
                match (quote, byte) {
                    (Some(expected), _) if byte == expected => quote = None,
                    (Some(_), _) => {}
                    (None, b'"' | b'\'') => quote = Some(byte),
                    (None, b'=') => attributes += 1,
                    (None, b'>') => {
                        end = Some(index);
                        break;
                    }
                    (None, b'x')
                        if tag[index..].starts_with(b"xmlns")
                            && tag[index - 1].is_ascii_whitespace() =>
                    {
                        namespaces += 1;
                    }
                    _ => {}
                }
            }
            let Some(end) = end else {
                if tag.len() > MAX_TAG_BYTES {
                    return Err(over("bytes in a start tag"));
                }
                break;
            };

            elements += 1;
            if elements > MAX_ELEMENTS {
                return Err(over("elements"));
            }
            if attributes > MAX_TAG_ATTRIBUTES {
                return Err(over("attributes of an element"));
            }
            if in_scope + namespaces > MAX_NAMESPACES_IN_SCOPE {
                return Err(over("namespaces in scope"));
            }
            if tag[end - 1] != b'/' {
                in_scope += namespaces;
                open.push(namespaces);
            }
            at += end;
        }
    }

    Ok(())
}

/// Joins a prefix and a local name.
fn qualified(prefix: Option<&str>, local: &str) -> String {
    match prefix {
        Some(prefix) if !prefix.is_empty() => format!("{prefix}:{local}"),
        _ => local.to_owned(),
    }
}

/// Streams the inclusive canonical form without comments into a buffer.
fn canonical(tree: &Document<'_>, skip: Option<NodeId>) -> Result<Vec<u8>, DteError> {
    let options = C14nStreamOptions {
        exclusive: false,
        with_comments: false,
        include_top_level_misc: true,
        inclusive_prefixes: &[],
        skip_node: skip,
        id_attrs: &[],
        initial_ids: &[],
        expected_root_id: None,
    };
    let mut output = Vec::new();

    tree.stream_c14n_chunks::<Infallible>(&options, |chunk| {
        output.extend_from_slice(chunk);
        Ok(())
    })
    .map_err(|_| DteError::InvalidXml("the document cannot be canonicalized".to_owned()))?;

    Ok(output)
}

/// Splits the XML declaration from the rest, since the parser never sees it.
fn split_declaration(xml: &str) -> (&str, &str) {
    let is_declaration = xml
        .strip_prefix("<?xml")
        .is_some_and(|rest| rest.starts_with(|next: char| next.is_ascii_whitespace()));

    match xml.find("?>") {
        Some(end) if is_declaration => (&xml[..end], &xml[end + 2..]),
        _ => ("", xml),
    }
}

/// Reads `name="value"` from a declaration.
fn pseudo_attribute(declaration: &str, name: &str) -> Option<String> {
    let after = declaration.split_once(name)?.1.trim_start();
    let quoted = after.strip_prefix('=')?.trim_start();
    let quote = quoted.chars().next().filter(|&c| c == '"' || c == '\'')?;

    quoted[1..]
        .split_once(quote)
        .map(|(value, _)| value.to_owned())
}
