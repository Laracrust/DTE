use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};

use super::{Taxes, serialize_number, serialize_optional_number, validate_with};
use crate::validation::rules::{self, ITEM};

/// Returns the quantity of a line that does not state one.
fn one() -> f64 {
    1.0
}

/// One line of a document.
///
/// Prices and quantities are floats as in PHP; the line total is whole pesos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Name, at most 80 characters.
    pub name: String,
    /// Price of one unit.
    #[serde(serialize_with = "serialize_number")]
    pub unit_price: f64,
    /// Units, up to 6 decimals.
    #[serde(default = "one", serialize_with = "serialize_number")]
    pub quantity: f64,
    /// Longer text.
    #[serde(default)]
    pub description: Option<String>,
    /// Unit of measure.
    #[serde(default)]
    pub unit: Option<String>,
    /// Product code.
    #[serde(default)]
    pub code: Option<String>,
    /// Kind of the product code, such as `INT1`.
    #[serde(default)]
    pub code_type: Option<String>,
    /// Discount as a percentage; it wins over `discount_amount`.
    #[serde(default, serialize_with = "serialize_number")]
    pub discount_percentage: f64,
    /// Discount in pesos.
    #[serde(default, serialize_with = "serialize_optional_number")]
    pub discount_amount: Option<f64>,
    /// Whether the line is exempt from IVA.
    #[serde(default)]
    pub exempt: bool,
    /// Additional taxes and retentions.
    #[serde(default)]
    pub taxes: Taxes,
}

impl Item {
    /// Creates a line of one unit.
    #[must_use]
    pub fn new(name: impl Into<String>, unit_price: impl Into<f64>) -> Self {
        Self {
            name: name.into(),
            unit_price: unit_price.into(),
            quantity: one(),
            description: None,
            unit: None,
            code: None,
            code_type: None,
            discount_percentage: 0.0,
            discount_amount: None,
            exempt: false,
            taxes: Taxes::default(),
        }
    }

    /// Sets the units.
    #[must_use]
    pub fn quantity(mut self, quantity: impl Into<f64>) -> Self {
        self.quantity = quantity.into();
        self
    }

    /// Sets the longer text.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the unit of measure.
    #[must_use]
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Sets the product code.
    #[must_use]
    pub fn code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Sets the kind of the product code.
    #[must_use]
    pub fn code_type(mut self, code_type: impl Into<String>) -> Self {
        self.code_type = Some(code_type.into());
        self
    }

    /// Sets the discount as a percentage.
    #[must_use]
    pub fn discount_percentage(mut self, percentage: impl Into<f64>) -> Self {
        self.discount_percentage = percentage.into();
        self
    }

    /// Sets the discount in pesos.
    #[must_use]
    pub fn discount_amount(mut self, amount: impl Into<f64>) -> Self {
        self.discount_amount = Some(amount.into());
        self
    }

    /// Sets whether the line is exempt from IVA.
    #[must_use]
    pub fn exempt(mut self, exempt: bool) -> Self {
        self.exempt = exempt;
        self
    }

    /// Adds an additional tax or retention of `amount` pesos.
    #[must_use]
    pub fn tax(mut self, code: u32, amount: i64) -> Self {
        self.taxes.put(code, amount);
        self
    }

    /// Returns the discount of the line: the percentage when positive, else the positive amount.
    #[must_use]
    pub fn calculate_discount(&self) -> f64 {
        if self.discount_percentage > 0.0 {
            return self.unit_price * self.quantity * (self.discount_percentage / 100.0);
        }

        self.discount_amount.unwrap_or_default().max(0.0)
    }

    /// Returns price times quantity less discount, rounded half away from zero to whole pesos.
    #[must_use]
    pub fn calculate_amount(&self) -> i64 {
        (self.unit_price * self.quantity - self.calculate_discount()).round() as i64
    }

    /// Checks the line against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field. A non-finite number is refused too.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        // Serialization turns a non-finite number into null, which the table would let through.
        let numbers = [
            ("unit_price", self.unit_price),
            ("quantity", self.quantity),
            ("discount_percentage", self.discount_percentage),
            ("discount_amount", self.discount_amount.unwrap_or_default()),
        ];

        if let Some((field, _)) = numbers.iter().find(|(_, number)| !number.is_finite()) {
            let mut errors = InvalidInput::new();
            rules::fail(&mut errors, field, "must be a number");

            return Err(errors);
        }

        validate_with(self, ITEM)
    }
}
