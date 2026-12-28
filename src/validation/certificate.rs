//! The rule for an uploaded certificate file.

use std::fmt;

use laravel::validation::{Field, RuleError, ValidationRule};

use crate::certificate::DigitalCertificate;

/// Accepts a PKCS#12 certificate that opens with the password and is valid now.
///
/// The password is read from the `password` field unless told otherwise. PHP `sii_certificate`
/// and the `SiiCertificate` rule. PHP also checks the upload's MIME type; only a PKCS#12 file
/// opens, so this rule does not.
///
/// ```no_run
/// use laracrust_dte::validation::ValidCertificate;
/// use laravel::http::UploadedFile;
/// use laravel::validation::Validate;
///
/// #[derive(Validate)]
/// struct ImportCertificate {
///     #[validate(required, ValidCertificate::new())]
///     certificate: Option<UploadedFile>,
///     password: String,
/// }
/// ```
#[derive(Clone)]
pub struct ValidCertificate {
    password_field: String,
    password: Option<String>,
}

impl fmt::Debug for ValidCertificate {
    /// Writes the field name and hides a given password.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValidCertificate")
            .field("password_field", &self.password_field)
            .finish_non_exhaustive()
    }
}

impl Default for ValidCertificate {
    /// Reads the password from the `password` field.
    fn default() -> Self {
        Self {
            password_field: "password".to_owned(),
            password: None,
        }
    }
}

impl ValidCertificate {
    /// Creates the rule that reads the `password` field.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the password from another field.
    #[must_use]
    pub fn password_field(mut self, name: impl Into<String>) -> Self {
        self.password_field = name.into();
        self
    }

    /// Uses this password instead of a field.
    #[must_use]
    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }

    /// Returns whether the bytes open with the password and the certificate is valid now.
    ///
    /// An empty password is never accepted.
    #[must_use]
    pub fn accepts(bytes: &[u8], password: &str) -> bool {
        !password.is_empty()
            && DigitalCertificate::from_pkcs12(bytes, password)
                .is_ok_and(|certificate| certificate.is_valid_at(laravel::now().timestamp()))
    }
}

impl ValidationRule for ValidCertificate {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let password = self.password.as_deref().or_else(|| {
            field
                .get(&self.password_field)
                .and_then(|value| value.as_str())
        });
        let file = field.value.and_then(|value| value.as_file());
        let bytes = match (file, field.value.and_then(|value| value.as_str())) {
            (Some(file), _) => file.bytes().await.ok(),
            (None, text) => text.map(|text| text.as_bytes().to_vec()),
        };

        if let (Some(bytes), Some(password)) = (bytes, password)
            && Self::accepts(&bytes, password)
        {
            return Ok(());
        }

        Err(field.reject("The Digital Certificate is invalid, wrong password or expired."))
    }
}
