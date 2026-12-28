//! Documents and responses received from other taxpayers.
//!
//! Anyone can mail XML here: it is size limited, DTDs are refused, and data is read only from
//! elements their signature covers. A signature proves integrity, not who signed; SII is asked
//! about each document.

mod documents;
mod response;
mod verifier;

pub use verifier::DteAuthenticityVerifier;

use laravel::db;
use laravel::model::create;

use crate::data::InboundEmailData;
use crate::error::DteError;
use crate::mailbox::MAX_XML_BYTES;
use crate::models::{SiiInboundDocument, SiiInterchangeLog};
use crate::xml::{NodeId, XmlDocument, verify};

/// Processes one email: an `EnvioDTE` stores its documents, a `RespuestaDTE` updates ours.
/// Returns the documents stored or updated. A `message_id` already processed does nothing.
///
/// # Errors
///
/// Returns [`DteError::Inbound`], [`DteError::InvalidXml`] or [`DteError::InvalidSignature`] for
/// a refused message, and the failures of SII and the database. Nothing is stored then.
pub async fn process_inbound(email: &InboundEmailData) -> laravel::Result<Vec<SiiInboundDocument>> {
    if email.xml_attachment.len() > MAX_XML_BYTES {
        return Err(refused("the XML is too large").into());
    }

    let message_id = column(&email.message_id);

    if !message_id.is_empty()
        && SiiInterchangeLog::query()
            .use_write_connection()
            .filter(SiiInterchangeLog::message_id.eq(message_id.clone()))
            .first()
            .await?
            .is_some()
    {
        return Ok(Vec::new());
    }

    let xml = XmlDocument::parse(&email.xml_attachment)?;
    let root = xml.root_element()?;

    match xml.name(root) {
        Some("EnvioDTE") => {
            let envelope = documents::read(&xml, root)?;
            let checked = documents::check(envelope).await?;

            db::transaction(async |_| {
                let log = log(email, &checked.receiver.format_basic()).await?;

                documents::store(&checked, log).await
            })
            .await
        }
        Some("RespuestaDTE") => {
            let answer = response::read(&xml, root)?;

            db::transaction(async |_| {
                log(email, &answer.issuer.format_basic()).await?;
                response::apply(&answer).await?;

                Ok(Vec::new())
            })
            .await
        }
        _ => Err(refused("unsupported root XML element").into()),
    }
}

/// Records the email; the unique `message_id` stops an overlapping run here.
async fn log(email: &InboundEmailData, recipient: &str) -> laravel::Result<i64> {
    let message_id = column(&email.message_id);
    let log = create!(SiiInterchangeLog {
        message_id: (!message_id.is_empty()).then_some(message_id),
        direction: "in",
        kind: "email",
        sender: column(&email.sender),
        recipient: recipient.to_owned(),
        subject: Some(column(&email.subject)),
        processed_at: Some(laravel::now().timestamp()),
    })
    .await?;

    Ok(log.id)
}

/// Fits text a stranger wrote into a `string` column.
fn column(text: &str) -> String {
    text.chars().take(255).collect()
}

fn refused(why: &str) -> DteError {
    DteError::Inbound(why.to_owned())
}

/// Returns `node` after its signature, referenced by its `ID`, is found to cover it.
fn signed(xml: &XmlDocument, node: NodeId) -> Result<NodeId, DteError> {
    let id = xml
        .attribute(node, "ID")
        .ok_or_else(|| refused("a signed element has no ID"))?;

    if verify(xml, Some(id))? != node {
        return Err(refused("a signature covers another element"));
    }

    Ok(node)
}

/// The only child element with the name.
fn child(xml: &XmlDocument, node: NodeId, name: &str) -> Result<NodeId, DteError> {
    match xml.children_named(node, name).as_slice() {
        [child] => Ok(*child),
        _ => Err(refused(&format!("expected one {name}"))),
    }
}

/// The trimmed text at a path of only children.
fn text(xml: &XmlDocument, node: NodeId, path: &[&str]) -> Result<String, DteError> {
    let found = path
        .iter()
        .try_fold(node, |node, name| child(xml, node, name))?;

    Ok(xml.text(found).trim().to_owned())
}
