use async_trait::async_trait;
use laracrust_rut::Rut;

/// Where the interchange email of a taxpayer is looked up.
///
/// SII publishes no documented web service for it, so the default knows no address: bind one that
/// reads the list downloaded from the SII portal, or your own records.
#[async_trait]
pub trait ExchangeDirectory: Send + Sync {
    /// Returns the address `rut` receives documents at, or `None` when unknown.
    ///
    /// # Errors
    ///
    /// Returns the failure of looking it up.
    async fn exchange_email(&self, rut: &Rut) -> laravel::Result<Option<String>>;
}
