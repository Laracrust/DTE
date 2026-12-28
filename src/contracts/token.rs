use async_trait::async_trait;
use laracrust_rut::Rut;

use crate::data::Token;

/// Authenticates against SII and keeps the token.
///
/// PHP's `retryWithFreshToken(callable)` is [`refresh`](Self::refresh) followed by one more
/// attempt of the caller.
#[async_trait]
pub trait TokenProvider: Send + Sync {
    /// Returns a usable token of `issuer`, cached when possible.
    ///
    /// # Errors
    ///
    /// Returns the failure of authenticating.
    async fn token(&self, issuer: &Rut, base_url: Option<&str>) -> laravel::Result<Token>;

    /// Drops the cached token and authenticates again.
    ///
    /// # Errors
    ///
    /// Returns the failure of authenticating.
    async fn refresh(&self, issuer: &Rut, base_url: Option<&str>) -> laravel::Result<Token>;
}
