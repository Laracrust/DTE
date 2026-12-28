use laravel::time::civil::Date;
use laravel::validation::InvalidInput;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{lenient_date, validate_with};
use crate::enums::{DteType, ReferenceType};
use crate::validation::rules::REFERENCE;

/// What a reference points to: another tax document, or a commercial one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ReferenceDocumentType {
    /// A tax document, serialized as its number.
    Dte(DteType),
    /// Any other document, serialized as its text code.
    Other(ReferenceType),
}

impl From<DteType> for ReferenceDocumentType {
    /// Refers to a tax document.
    fn from(document_type: DteType) -> Self {
        Self::Dte(document_type)
    }
}

impl From<ReferenceType> for ReferenceDocumentType {
    /// Refers to a commercial document.
    fn from(reference_type: ReferenceType) -> Self {
        Self::Other(reference_type)
    }
}

impl<'de> Deserialize<'de> for ReferenceDocumentType {
    /// Reads a reference code first, then a tax document code written as a number or a text.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;

        if value.is_string()
            && let Ok(reference_type) = ReferenceType::deserialize(&value)
        {
            return Ok(Self::Other(reference_type));
        }

        DteType::deserialize(value)
            .map(Self::Dte)
            .map_err(D::Error::custom)
    }
}

/// A reference from a document to another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceData {
    /// Kind of the referenced document.
    pub document_type: ReferenceDocumentType,
    /// Its folio or number.
    #[serde(default)]
    pub folio: Option<String>,
    /// Its date.
    #[serde(default, deserialize_with = "lenient_date")]
    pub date: Option<Date>,
    /// Why it is referenced.
    #[serde(default)]
    pub reason: Option<String>,
    /// `1` annuls, `2` corrects text, `3` corrects amounts.
    #[serde(default)]
    pub reference_code: Option<i64>,
}

impl ReferenceData {
    /// Creates a reference to a document and its folio.
    #[must_use]
    pub fn new(document_type: impl Into<ReferenceDocumentType>, folio: impl Into<String>) -> Self {
        Self {
            document_type: document_type.into(),
            folio: Some(folio.into()),
            date: None,
            reason: None,
            reference_code: None,
        }
    }

    /// Sets the date of the referenced document.
    #[must_use]
    pub fn date(mut self, date: Date) -> Self {
        self.date = Some(date);
        self
    }

    /// Sets why it is referenced.
    #[must_use]
    pub fn reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    /// Sets the correction the reference performs.
    #[must_use]
    pub fn reference_code(mut self, code: i64) -> Self {
        self.reference_code = Some(code);
        self
    }

    /// Checks the reference against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        validate_with(self, REFERENCE)
    }
}
