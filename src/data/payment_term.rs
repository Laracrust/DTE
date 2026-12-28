use laravel::time::civil::Date;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};

use super::validate_with;
use crate::validation::rules::PAYMENT_TERM;

/// How and until when a document is paid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentTermData {
    /// `1` cash, `2` credit, `3` free of charge.
    pub condition: String,
    /// Due date.
    pub expiration_date: Date,
}

impl PaymentTermData {
    /// Creates a payment term.
    #[must_use]
    pub fn new(condition: impl Into<String>, expiration_date: Date) -> Self {
        Self {
            condition: condition.into(),
            expiration_date,
        }
    }

    /// Checks the term against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        validate_with(self, PAYMENT_TERM)
    }
}
