//! Cuts the TED out of a compiled document, as the text the barcode carries.

use uppsala::{C14nStreamOptions, Parser, XPathEvaluator};

use crate::encoding::to_latin1;
use crate::error::DteError;

/// Returns the `TED` element of a compiled document as one line of ISO-8859-1 bytes.
///
/// The element is canonicalized (C14N, without comments) and the white space between its tags and
/// every line break are removed. A DTD is refused.
///
/// # Errors
///
/// Returns [`DteError::InvalidTed`] when the XML cannot be parsed or has no
/// `DTE/Documento/TED` element.
pub fn extract_ted(xml: &str) -> Result<Vec<u8>, DteError> {
    let canonical = canonical_ted(xml)?;
    let mut ted = String::with_capacity(canonical.len());

    // C14N escapes `<` everywhere and `>` in text, so after the last `>` of each piece comes the
    // text that precedes the next tag; a blank one is indentation.
    for (index, piece) in canonical.split('<').enumerate() {
        if index > 0 {
            ted.push('<');
        }

        match piece.rsplit_once('>') {
            Some((tag, text)) if text.trim_ascii().is_empty() => {
                ted.push_str(tag);
                ted.push('>');
            }
            _ => ted.push_str(piece),
        }
    }

    ted.retain(|character| !matches!(character, '\r' | '\n'));

    Ok(to_latin1(&ted))
}

/// Returns the canonical XML of the `TED` element.
fn canonical_ted(xml: &str) -> Result<String, DteError> {
    let invalid = || DteError::InvalidTed("The XML payload is invalid.".to_owned());

    // The stored text is UTF-8 while its declaration still names ISO-8859-1, so drop it.
    let body = match xml.strip_prefix("<?xml") {
        Some(rest) => rest.split_once("?>").ok_or_else(invalid)?.1,
        None => xml,
    };

    let mut document = Parser::new()
        .with_forbid_dtd(true)
        .parse(body)
        .map_err(|_| invalid())?
        .clone_as_static();
    document.prepare_xpath();

    let ted = XPathEvaluator::new()
        .select_nodes(&document, document.root(), "//DTE/Documento/TED")
        .map_err(|_| invalid())?
        .into_iter()
        .next()
        .ok_or_else(|| {
            DteError::InvalidTed("The XML payload does not contain a TED element.".to_owned())
        })?;

    let (mut subtree, node) = document
        .clone_subtree_as_document(ted, true)
        .ok_or_else(invalid)?;

    if subtree.document_element().is_none() {
        let root = subtree.root();
        subtree.append_child(root, node);
    }

    let options = C14nStreamOptions {
        exclusive: false,
        with_comments: false,
        include_top_level_misc: false,
        inclusive_prefixes: &[],
        skip_node: None,
        id_attrs: &[],
        initial_ids: &[],
        expected_root_id: None,
    };
    let mut canonical = Vec::new();

    subtree
        .stream_c14n_chunks::<()>(&options, |chunk| {
            canonical.extend_from_slice(chunk);
            Ok(())
        })
        .map_err(|_| invalid())?;

    String::from_utf8(canonical).map_err(|_| invalid())
}
