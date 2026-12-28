use laracrust_rut::Rut;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};

use super::{serialize_rut, validate_with};
use crate::validation::rules::RECEIVER;

/// Who a document is issued to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiverData {
    /// RUT of the receiver.
    #[serde(serialize_with = "serialize_rut")]
    pub rut: Rut,
    /// Legal name.
    pub name: String,
    /// Business line (giro).
    #[serde(default)]
    pub activity: Option<String>,
    /// Email address.
    #[serde(default)]
    pub email: Option<String>,
    /// Street address.
    #[serde(default)]
    pub address: Option<String>,
    /// Commune.
    #[serde(default)]
    pub commune: Option<String>,
    /// City.
    #[serde(default)]
    pub city: Option<String>,
}

impl ReceiverData {
    /// Creates a receiver with its RUT and name.
    #[must_use]
    pub fn new(rut: Rut, name: impl Into<String>) -> Self {
        Self {
            rut,
            name: name.into(),
            activity: None,
            email: None,
            address: None,
            commune: None,
            city: None,
        }
    }

    /// Sets the business line.
    #[must_use]
    pub fn activity(mut self, activity: impl Into<String>) -> Self {
        self.activity = Some(activity.into());
        self
    }

    /// Sets the email address.
    #[must_use]
    pub fn email(mut self, email: impl Into<String>) -> Self {
        self.email = Some(email.into());
        self
    }

    /// Sets the street address.
    #[must_use]
    pub fn address(mut self, address: impl Into<String>) -> Self {
        self.address = Some(address.into());
        self
    }

    /// Sets the commune.
    #[must_use]
    pub fn commune(mut self, commune: impl Into<String>) -> Self {
        self.commune = Some(commune.into());
        self
    }

    /// Sets the city.
    #[must_use]
    pub fn city(mut self, city: impl Into<String>) -> Self {
        self.city = Some(city.into());
        self
    }

    /// Checks the receiver against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        validate_with(self, RECEIVER)
    }
}
