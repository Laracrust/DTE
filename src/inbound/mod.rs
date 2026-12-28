//! Documents and responses received from other taxpayers.
//!
//! Anyone can mail XML here: it is size limited, DTDs are refused, and data is read only from
//! elements their signature covers. A signature proves integrity, not who signed; SII is asked
//! about each document.

mod documents;
mod response;
mod verifier;

pub use verifier::DteAuthenticityVerifier;

use std::any::Any;
use std::sync::Arc;

use laracrust_rut::Rut;
use laravel::db;
use laravel::model::create;
use sha1::{Digest, Sha1};

use crate::config::DteConfig;
use crate::contracts::TenantResolver;
use crate::data::InboundEmailData;
use crate::error::DteError;
use crate::mailbox::MAX_XML_BYTES;
use crate::models::{SiiInboundDocument, SiiInterchangeLog};
use crate::xml::{NodeId, Verifier, XmlDocument};

/// Processes one email: an `EnvioDTE` stores its documents, a `RespuestaDTE` updates ours.
/// Returns the documents stored or updated. The same XML under the same `message_id` does nothing
/// a second time.
///
/// # Errors
///
/// Returns [`DteError::Inbound`], [`DteError::InvalidXml`] or [`DteError::InvalidSignature`] for
/// a refused message, and the failures of SII and the database. Nothing is stored then.
pub async fn process_inbound(email: &InboundEmailData) -> laravel::Result<Vec<SiiInboundDocument>> {
    if email.xml_attachment.len() > MAX_XML_BYTES {
        return Err(refused("the XML is too large").into());
    }

    if let Some(message_id) = dedup_key(email)
        && SiiInterchangeLog::query()
            .use_write_connection()
            .filter(SiiInterchangeLog::message_id.eq(message_id))
            .first()
            .await?
            .is_some()
    {
        return Ok(Vec::new());
    }

    // Parsing and signature checks are CPU work that would stall the async runtime.
    let attachment = email.xml_attachment.clone();

    match laravel::task::spawn_blocking(move || read(&attachment)).await?? {
        Message::Envelope(envelope) => {
            let checked = documents::check(envelope).await?;

            db::transaction(async |_| {
                let log = log(email, &checked.receiver.format_basic()).await?;

                documents::store(&checked, log).await
            })
            .await
        }
        Message::Response(answer) => {
            tenant(&answer.issuer).await?;

            db::transaction(async |_| {
                log(email, &answer.issuer.format_basic()).await?;
                response::apply(&answer).await?;

                Ok(Vec::new())
            })
            .await
        }
    }
}

/// What a message says, once its signatures were checked.
enum Message {
    Envelope(documents::Envelope),
    Response(response::Response),
}

/// Parses the XML of a message and verifies its signatures.
fn read(attachment: &str) -> Result<Message, DteError> {
    let xml = XmlDocument::parse_external(attachment)?;
    let root = xml.root_element()?;

    match xml.name(root) {
        Some("EnvioDTE") => documents::read(&Verifier::new(&xml)?, root).map(Message::Envelope),
        Some("RespuestaDTE") => response::read(&Verifier::new(&xml)?, root).map(Message::Response),
        _ => Err(refused("unsupported root XML element")),
    }
}

/// The tenant of the RUT a message is addressed to. Without one, only the configured company is
/// served, so that mail for a stranger never reaches SII or the database.
async fn tenant(rut: &Rut) -> laravel::Result<Arc<dyn Any + Send + Sync>> {
    let resolver = laravel::resolve::<dyn TenantResolver>().await?;

    if let Some(tenant) = resolver.tenant(rut.clone()).await? {
        return Ok(Arc::from(tenant));
    }

    let config = laravel::config();

    match &config.section::<DteConfig>().company {
        Some(company) if company.issuer.rut != *rut => Err(refused("unknown receiver").into()),
        _ => Ok(Arc::new(())),
    }
}

/// What makes a message the same one. The XML takes part: a `Message-ID` alone could be claimed
/// in advance by another sender.
fn dedup_key(email: &InboundEmailData) -> Option<String> {
    let hash: String = Sha1::digest(email.xml_attachment.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let message_id = column(&email.message_id);

    // 214 characters leave room for `#` and the hash in the column.
    (!message_id.is_empty()).then(|| {
        let message_id: String = message_id.chars().take(214).collect();
        format!("{message_id}#{hash}")
    })
}

/// Records the email; the unique `message_id` stops an overlapping run here.
async fn log(email: &InboundEmailData, recipient: &str) -> laravel::Result<i64> {
    let log = create!(SiiInterchangeLog {
        message_id: dedup_key(email),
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
    // PostgreSQL refuses NUL, which would make the message fail for ever.
    text.chars().filter(|&c| c != '\0').take(255).collect()
}

fn refused(why: &str) -> DteError {
    DteError::Inbound(why.to_owned())
}

/// Returns `node` after its signature, referenced by its `ID`, is found to cover it.
fn signed(verifier: &Verifier<'_>, node: NodeId) -> Result<NodeId, DteError> {
    let id = verifier
        .document
        .attribute(node, "ID")
        .ok_or_else(|| refused("a signed element has no ID"))?;

    if verifier.verify(Some(id))? != node {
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
