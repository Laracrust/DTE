//! Purchase and sales books (IECV).
//!
//! [`IecvBook`] writes, signs and files the book of one month.

mod service;
mod xml;

use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use laracrust_rut::Rut;
use laravel::task;
use laravel::time::civil::Date;

pub use xml::IecvPurchaseData;

/// The book of one company and month, before it is written.
///
/// ```no_run
/// # use laracrust_dte::{Rut, iecv::IecvBook, models::SiiDte};
/// # async fn example(dtes: Vec<SiiDte>) -> laravel::Result<()> {
/// let book = IecvBook::new(Rut::from_num(76_123_456), "2026-11")
///     .send_sales(&dtes)
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct IecvBook {
    issuer: Rut,
    period: String,
    sender: Option<Rut>,
    resolution_date: Option<Date>,
    resolution_number: Option<u32>,
    common_iva_factor: Option<f64>,
}

impl IecvBook {
    /// The book of `issuer` for `period`, written `YYYY-MM`.
    #[must_use]
    pub fn new(issuer: Rut, period: impl Into<String>) -> Self {
        Self {
            issuer,
            period: period.into(),
            sender: None,
            resolution_date: None,
            resolution_number: None,
            common_iva_factor: None,
        }
    }

    /// Sets who sends the book; the sender resolver answers by default.
    #[must_use]
    pub fn sender(mut self, sender: Rut) -> Self {
        self.sender = Some(sender);
        self
    }

    /// Sets the date of the SII resolution; the issuer's by default.
    #[must_use]
    pub fn resolution_date(mut self, date: Date) -> Self {
        self.resolution_date = Some(date);
        self
    }

    /// Sets the number of the SII resolution; the issuer's by default.
    #[must_use]
    pub fn resolution_number(mut self, number: u32) -> Self {
        self.resolution_number = Some(number);
        self
    }

    /// Sets the share of common-use IVA that is credit (`FctProp`), such as `0.6`.
    #[must_use]
    pub fn common_iva_factor(mut self, factor: f64) -> Self {
        self.common_iva_factor = Some(factor);
        self
    }
}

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

/// Wakes the thread parked in [`block_on`].
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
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
