//! Queued work.

mod compile_dte;
mod poll_dte;
mod poll_envelope;
mod poll_iecv;
mod process_envelope;

pub use compile_dte::CompileDte;
pub use poll_dte::PollDte;
pub use poll_envelope::PollEnvelope;
pub use poll_iecv::PollIecvTrackIdJob;
pub use process_envelope::ProcessEnvelope;

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use laravel::task;
use serde_json::{Map, Value};

use crate::error::DteError;
use crate::xml::{NodeId, XmlDocument};

/// Runs a gateway call on a blocking thread, so that jobs and commands stay `Send`.
///
/// shortcut: the gateways' futures can't be proven `Send` (their async closures hit a compiler
/// limit), so they are driven where `Send` is not asked; call them directly once they are.
///
/// # Errors
///
/// Returns the failure of `call`, or of the thread running it.
pub(crate) async fn off_task<T, F>(call: impl FnOnce() -> F + Send + 'static) -> laravel::Result<T>
where
    T: Send + 'static,
    F: Future<Output = laravel::Result<T>>,
{
    task::spawn_blocking(move || block_on(call())).await?
}

/// Polls `future` on this thread until it is ready.
fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);

    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

/// Wakes the thread of [`block_on`].
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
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
