//! The rule for an uploaded or pasted CAF file.

use laracrust_rut::Rut;
use laravel::validation::{Field, RuleError, ValidationRule};

use crate::caf::CafData;

/// Accepts a CAF, as an uploaded file or as XML text, that [`CafData::parse`] accepts.
///
/// PHP `sii_caf`. PHP also checks the upload's MIME type; the parser refuses anything that is
/// not CAF XML, so this rule does not.
///
/// ```no_run
/// use laracrust_dte::validation::ValidCaf;
/// use laravel::validation::Validate;
///
/// #[derive(Validate)]
/// struct ImportCaf {
///     #[validate(required, ValidCaf::new().issuer("76.123.456-0"))]
///     caf: String,
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct ValidCaf {
    issuer: Option<String>,
}

impl ValidCaf {
    /// Creates the rule without an issuer check.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Also requires the CAF to belong to a RUT: the value of the field with this name, else
    /// this text read as a RUT.
    #[must_use]
    pub fn issuer(mut self, field_or_rut: impl Into<String>) -> Self {
        self.issuer = Some(field_or_rut.into());
        self
    }

    /// Returns whether the bytes are a usable CAF of the expected RUT, if one is given.
    #[must_use]
    pub fn accepts(bytes: &[u8], expected: Option<&str>) -> bool {
        let Ok(data) = CafData::decode(bytes).and_then(|xml| CafData::parse(&xml)) else {
            return false;
        };

        expected.is_none_or(|expected| Rut::parse(expected).is_ok_and(|rut| rut == data.issuer))
    }
}

impl ValidationRule for ValidCaf {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let expected = self.issuer.as_deref().map(|name| {
            field
                .get(name)
                .and_then(|value| value.as_str())
                .unwrap_or(name)
        });
        let file = field.value.and_then(|value| value.as_file());
        let bytes = match (file, field.value.and_then(|value| value.as_str())) {
            (Some(file), _) => file.bytes().await.ok(),
            (None, text) => text.map(|text| text.as_bytes().to_vec()),
        };

        if bytes.is_some_and(|bytes| Self::accepts(&bytes, expected)) {
            return Ok(());
        }

        Err(field.reject("The CAF folio file is invalid or is not properly signed"))
    }
}
