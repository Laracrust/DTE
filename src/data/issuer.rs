use laracrust_rut::Rut;
use laravel::validation::InvalidInput;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{serialize_rut, to_value};
use crate::validation::rules::{self, ISSUER};

/// The economic activity (Acteco) of an issuer: one code, or a list of up to four.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ActivityCode {
    /// A single code.
    One(String),
    /// Several codes.
    Many(Vec<String>),
}

impl Default for ActivityCode {
    /// An empty code, which validation reports as missing.
    fn default() -> Self {
        Self::One(String::new())
    }
}

impl From<&str> for ActivityCode {
    /// Takes a single code.
    fn from(code: &str) -> Self {
        Self::One(code.to_owned())
    }
}

impl From<String> for ActivityCode {
    /// Takes a single code.
    fn from(code: String) -> Self {
        Self::One(code)
    }
}

impl From<Vec<&str>> for ActivityCode {
    /// Takes several codes.
    fn from(codes: Vec<&str>) -> Self {
        Self::Many(codes.into_iter().map(str::to_owned).collect())
    }
}

impl<'de> Deserialize<'de> for ActivityCode {
    /// Reads a code or a list of codes, written as texts or numbers.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = |value: Value| match value {
            Value::String(text) => Ok(text),
            Value::Number(number) => Ok(number.to_string()),
            _ => Err(D::Error::custom("an activity code is a text or a number")),
        };

        match Value::deserialize(deserializer)? {
            Value::Array(codes) => codes
                .into_iter()
                .map(text)
                .collect::<Result<_, _>>()
                .map(Self::Many),
            value => text(value).map(Self::One),
        }
    }
}

/// The company that issues documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuerData {
    /// RUT of the company.
    #[serde(serialize_with = "serialize_rut")]
    pub rut: Rut,
    /// Legal name.
    pub name: String,
    /// Business line (giro).
    pub activity: String,
    /// Acteco codes.
    pub activity_code: ActivityCode,
    /// Street address.
    pub address: String,
    /// Commune.
    pub commune: String,
    /// Date of the SII resolution that authorized electronic issuing, as `YYYY-MM-DD`.
    pub resolution_date: String,
    /// Number of that resolution; `0` in certification.
    #[serde(default)]
    pub resolution_number: u32,
    /// City.
    #[serde(default)]
    pub city: Option<String>,
    /// Phone number.
    #[serde(default)]
    pub telephone: Option<String>,
    /// Email address.
    #[serde(default)]
    pub email: Option<String>,
    /// Branch name.
    #[serde(default)]
    pub branch: Option<String>,
}

impl IssuerData {
    /// Creates an issuer; the other legal fields are required too and set afterwards.
    #[must_use]
    pub fn new(rut: Rut, name: impl Into<String>) -> Self {
        Self {
            rut,
            name: name.into(),
            activity: String::new(),
            activity_code: ActivityCode::default(),
            address: String::new(),
            commune: String::new(),
            resolution_date: String::new(),
            resolution_number: 0,
            city: None,
            telephone: None,
            email: None,
            branch: None,
        }
    }

    /// Sets the business line.
    #[must_use]
    pub fn activity(mut self, activity: impl Into<String>) -> Self {
        self.activity = activity.into();
        self
    }

    /// Sets the Acteco code or codes.
    #[must_use]
    pub fn activity_code(mut self, code: impl Into<ActivityCode>) -> Self {
        self.activity_code = code.into();
        self
    }

    /// Sets the street address.
    #[must_use]
    pub fn address(mut self, address: impl Into<String>) -> Self {
        self.address = address.into();
        self
    }

    /// Sets the commune.
    #[must_use]
    pub fn commune(mut self, commune: impl Into<String>) -> Self {
        self.commune = commune.into();
        self
    }

    /// Sets the SII resolution date (`YYYY-MM-DD`) and number.
    #[must_use]
    pub fn resolution(mut self, date: impl Into<String>, number: u32) -> Self {
        self.resolution_date = date.into();
        self.resolution_number = number;
        self
    }

    /// Sets the city.
    #[must_use]
    pub fn city(mut self, city: impl Into<String>) -> Self {
        self.city = Some(city.into());
        self
    }

    /// Sets the phone number.
    #[must_use]
    pub fn telephone(mut self, telephone: impl Into<String>) -> Self {
        self.telephone = Some(telephone.into());
        self
    }

    /// Sets the email address.
    #[must_use]
    pub fn email(mut self, email: impl Into<String>) -> Self {
        self.email = Some(email.into());
        self
    }

    /// Sets the branch name.
    #[must_use]
    pub fn branch(mut self, branch: impl Into<String>) -> Self {
        self.branch = Some(branch.into());
        self
    }

    /// Checks the issuer against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field. Every problem with the Acteco codes is keyed
    /// `activity_code`.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        let mut value = to_value(self)?;

        // The table takes a list, so a single code is checked as a list of one.
        if let ActivityCode::One(code) = &self.activity_code
            && !code.is_empty()
        {
            value["activity_code"] = Value::from(vec![code.as_str()]);
        }

        let Err(errors) = rules::check(&value, ISSUER) else {
            return Ok(());
        };
        let mut renamed = InvalidInput::new();

        for (key, messages) in errors.errors() {
            let field = if key.starts_with("activity_code.") {
                "activity_code"
            } else {
                key.as_str()
            };

            for message in messages {
                renamed.add(field, message.as_str());
            }
        }

        Err(renamed)
    }
}
