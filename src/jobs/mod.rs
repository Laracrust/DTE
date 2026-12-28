//! Queued work.

mod compile_dte;
mod poll_dte;
mod poll_envelope;
mod poll_iecv;
mod process_envelope;
mod send_interchange;

pub use compile_dte::CompileDte;
pub use poll_dte::PollDte;
pub use poll_envelope::PollEnvelope;
pub use poll_iecv::PollIecvTrackIdJob;
pub use process_envelope::ProcessEnvelope;
pub use send_interchange::SendInterchangeEnvelope;

use laravel::config::queue::ConnectionConfig;
use serde_json::{Map, Value};

use crate::config::DteConfig;
use crate::error::DteError;
use crate::xml::{NodeId, XmlDocument};

/// Whether the tracking queue runs jobs as they are dispatched.
///
/// Such a `sync` queue ignores delays, so a poll that queued itself again would recurse forever:
/// it is left to the poll command instead.
fn tracking_runs_inline() -> bool {
    let config = laravel::config();
    let target = &config.section::<DteConfig>().queue.track;
    let name = target.connection.as_ref().unwrap_or(&config.queue.default);

    matches!(
        config.queue.connections.get(name),
        Some(ConnectionConfig::Sync)
    )
}

/// SII's XML answer as JSON, the form repairs are stored in: element names without prefix, text
/// for leaves and a list for a repeated name.
///
/// PHP's `json_encode` of a `SimpleXMLElement` loses every namespaced element, so it stores `{}`.
fn xml_to_json(document: &XmlDocument) -> Result<Value, DteError> {
    Ok(element(document, document.root_element()?))
}

/// One element of [`xml_to_json`].
fn element(document: &XmlDocument, node: NodeId) -> Value {
    let children = document.child_elements(node);

    if children.is_empty() {
        return Value::String(document.text(node).trim().to_owned());
    }

    let mut object = Map::new();

    for child in children {
        let name = document.name(child).unwrap_or_default().to_owned();
        let value = element(document, child);

        match object.get_mut(&name) {
            Some(Value::Array(list)) => list.push(value),
            Some(first) => *first = Value::Array(vec![first.take(), value]),
            None => {
                object.insert(name, value);
            }
        }
    }

    Value::Object(object)
}
