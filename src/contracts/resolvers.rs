use std::any::Any;

use async_trait::async_trait;
use laracrust_rut::Rut;

use crate::data::IssuerData;

/// Provides the issuer of a document.
#[async_trait]
pub trait IssuerResolver: Send + Sync {
    /// Returns the issuer with `rut`, or the default one for `None`; `None` when there is none.
    ///
    /// # Errors
    ///
    /// Returns the failure of looking the issuer up.
    async fn issuer(&self, rut: Option<Rut>) -> laravel::Result<Option<IssuerData>>;
}

/// Provides who sends the envelopes of an issuer.
#[async_trait]
pub trait SenderResolver: Send + Sync {
    /// Returns the sender of `issuer`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// Returns the failure of looking the sender up.
    async fn sender(&self, issuer: Rut) -> laravel::Result<Option<Rut>>;
}

/// Provides the tenant a RUT belongs to, in multi-business applications.
#[async_trait]
pub trait TenantResolver: Send + Sync {
    /// Returns the tenant of `rut`, or `None` for no tenant filter.
    ///
    /// # Errors
    ///
    /// Returns the failure of looking the tenant up.
    async fn tenant(&self, rut: Rut) -> laravel::Result<Option<Box<dyn Any + Send + Sync>>>;
}
