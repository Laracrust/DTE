use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};

use super::{serialize_number, validate_with};
use crate::enums::ModifierTarget;
use crate::validation::rules::GLOBAL_MODIFIER;

/// A discount or surcharge over the whole document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalModifierData {
    /// `D` for a discount, `R` for a surcharge.
    #[serde(rename = "type")]
    pub kind: String,
    /// `%` for a percentage, `$` for an amount.
    pub value_type: String,
    /// Percentage or pesos.
    #[serde(serialize_with = "serialize_number")]
    pub value: f64,
    /// SII code of the amounts it applies to; see [`ModifierTarget`].
    #[serde(default)]
    pub target: i64,
    /// Text of the modifier.
    #[serde(default)]
    pub description: Option<String>,
}

impl GlobalModifierData {
    /// Creates a modifier over the taxable items.
    #[must_use]
    pub fn new(
        kind: impl Into<String>,
        value_type: impl Into<String>,
        value: impl Into<f64>,
    ) -> Self {
        Self {
            kind: kind.into(),
            value_type: value_type.into(),
            value: value.into(),
            target: 0,
            description: None,
        }
    }

    /// Sets the amounts it applies to.
    #[must_use]
    pub fn target(mut self, target: ModifierTarget) -> Self {
        self.target = i64::from(target.code());
        self
    }

    /// Sets the text of the modifier.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Checks the modifier against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        validate_with(self, GLOBAL_MODIFIER)
    }
}
