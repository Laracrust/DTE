use std::time::Duration;

use laracrust_rut::Rut;
use laravel::cache;

use crate::config::DteConfig;
use crate::contracts::ExchangeDirectory;

/// The interchange email of a taxpayer, asked to the bound [`ExchangeDirectory`] and cached for
/// `dte.dim.addresses.days`.
pub struct RutEmailResolver;

impl RutEmailResolver {
    /// Returns the address, or `None` when unknown. Unknown addresses are not cached, and a
    /// failed lookup is logged and reads as unknown.
    ///
    /// # Errors
    ///
    /// Returns the failure of the cache or the container.
    pub async fn resolve(&self, rut: &Rut) -> laravel::Result<Option<String>> {
        let config = laravel::config();
        let dte = config.section::<DteConfig>();
        let store = match &dte.cache.store {
            Some(name) => cache::store(name)?,
            None => cache::manager().default_store()?,
        };
        let key = format!(
            "{}|exchange_email|rut:{}",
            dte.cache.prefix,
            rut.format_raw()
        );

        if dte.dim.addresses.cache
            && let Some(email) = store.get::<String>(&key).await?
        {
            return Ok(Some(email));
        }

        let directory = laravel::resolve::<dyn ExchangeDirectory>().await?;
        let email = match directory.exchange_email(rut).await {
            Ok(email) => email.filter(|email| !email.is_empty()),
            Err(error) => {
                tracing::warn!(rut = %rut.format_basic(), %error, "Exchange email lookup failed.");
                None
            }
        };

        if dte.dim.addresses.cache
            && let Some(email) = &email
        {
            let days = u64::from(dte.dim.addresses.days);

            store
                .put(&key, email, Duration::from_secs(days * 86_400))
                .await?;
        }

        Ok(email)
    }
}
