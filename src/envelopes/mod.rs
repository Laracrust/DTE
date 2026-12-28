//! Envelopes that carry documents to SII.
//!
//! Only the two entry points the document lifecycle calls are declared; both report
//! `DteError::EnvelopesUnavailable` until the packing
//! module is written.

use crate::error::DteError;
use crate::models::{SiiDte, SiiDteEnvelope};

/// Creates an envelope that holds only `dte`. Called inside the transaction that claims it.
///
/// # Errors
///
/// Always returns [`DteError::EnvelopesUnavailable`] for now.
pub(crate) async fn create_exclusive(_dte: &SiiDte) -> laravel::Result<SiiDteEnvelope> {
    Err(DteError::EnvelopesUnavailable.into())
}

/// Signs and uploads the envelope, now when `sync` is set and on the queue otherwise.
///
/// # Errors
///
/// Always returns [`DteError::EnvelopesUnavailable`] for now.
pub(crate) async fn process(
    _envelope: SiiDteEnvelope,
    _sync: bool,
) -> laravel::Result<SiiDteEnvelope> {
    Err(DteError::EnvelopesUnavailable.into())
}
