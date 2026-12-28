//! Purchase and sales books (IECV).
//!
//! [`IecvBook`] writes, signs and files the book of one month.

mod service;
mod xml;

use laracrust_rut::Rut;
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
