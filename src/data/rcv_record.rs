use laracrust_rut::Rut;
use laravel::time::civil::Date;

use crate::enums::DteType;

/// One row of the purchase and sales register that SII exports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcvRecord {
    /// RUT of the issuer.
    pub issuer: Rut,
    /// RUT of the receiver.
    pub receiver: Rut,
    /// Kind of document.
    pub document_type: DteType,
    /// Folio.
    pub folio: u64,
    /// Total in pesos.
    pub amount_total: i64,
    /// How SII classifies the transaction.
    pub characterization: String,
    /// Issue date.
    pub issued_on: Option<Date>,
    /// Date SII received it.
    pub received_on: Option<Date>,
    /// Date it was acknowledged.
    pub acknowledged_at: Option<Date>,
}
