//! The default certificate: the file of the configured disk.

use async_trait::async_trait;
use laracrust_rut::Rut;
use laravel::storage;

use crate::certificate::DigitalCertificate;
use crate::config::DteConfig;
use crate::contracts::CertificateResolver;
use crate::enums::DteEnvironment;

/// Reads `certificate.path` from `certificate.disk`, whatever RUT is asked for.
pub(crate) struct DiskCertificateResolver;

#[async_trait]
impl CertificateResolver for DiskCertificateResolver {
    async fn certificate(&self, _rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        let config = laravel::config();
        let dte = config.section::<DteConfig>();
        let disk = storage::disk(&dte.certificate.disk)?;

        if !disk.exists(&dte.certificate.path).await? {
            return Ok(None);
        }

        let environment = DteEnvironment::resolve(dte.environment.as_deref(), &config.app.env);
        let bytes = disk.get(&dte.certificate.path).await?;

        Ok(Some(DigitalCertificate::from_pkcs12(
            &bytes,
            dte.certificate_password(environment)?,
        )?))
    }
}
