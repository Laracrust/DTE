use async_trait::async_trait;
use laracrust_rut::Rut;

use crate::certificate::DigitalCertificate;
use crate::error::DteError;

/// Provides the certificate that signs for a RUT.
#[async_trait]
pub trait CertificateResolver: Send + Sync {
    /// Returns the certificate of `rut`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// Returns the failure of looking the certificate up or opening it.
    async fn certificate(&self, rut: Rut) -> laravel::Result<Option<DigitalCertificate>>;
}

/// A value of the application that holds a certificate, such as a company model.
pub trait Certifiable {
    /// Opens the certificate.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::Certificate`] when it cannot be opened.
    fn to_digital_certificate(&self) -> Result<DigitalCertificate, DteError>;
}
