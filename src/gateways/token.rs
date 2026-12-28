//! The cache of SII tokens, and the default [`TokenProvider`].

use std::time::Duration;

use async_trait::async_trait;
use laracrust_rut::Rut;
use laravel::cache::{self, Repository};

use super::{RestAuthGateway, SoapGateway};
use crate::config::DteConfig;
use crate::contracts::TokenProvider;
use crate::data::Token;
use crate::enums::TokenType;
use crate::error::DteError;

/// Longest life SII gives a token, in seconds.
const MAX_TTL: u64 = 60 * 60;

/// Seconds before expiry at which a REST token is replaced.
const REST_REFRESH_THRESHOLD: i64 = 300;

/// Longest one authentication may hold the lock, and longest another worker waits for it.
const LOCK_SECONDS: u64 = 120;

/// Authenticates against SII and keeps the tokens in the configured cache store.
///
/// Keys are `{prefix}|{soap|rest}_token|business:{rut}`. Authentication runs under a cache lock,
/// so workers that miss the same token do not all authenticate: those that wait take the token
/// the first one stored.
pub struct TokenAuthenticator;

#[async_trait]
impl TokenProvider for TokenAuthenticator {
    async fn token(&self, issuer: &Rut, base_url: Option<&str>) -> laravel::Result<Token> {
        match self.cached(TokenType::Soap, issuer).await? {
            Some(token) => Ok(token),
            None => self.renew(TokenType::Soap, issuer, base_url, None).await,
        }
    }

    async fn refresh(&self, issuer: &Rut, base_url: Option<&str>) -> laravel::Result<Token> {
        let rejected = self.cached(TokenType::Soap, issuer).await?;

        self.renew(TokenType::Soap, issuer, base_url, rejected)
            .await
    }
}

impl TokenAuthenticator {
    /// Returns a usable REST token of `issuer`, cached when possible.
    ///
    /// # Errors
    ///
    /// Returns the failure of authenticating, and [`DteError::TokenTtl`] for a configured TTL
    /// above what SII allows.
    pub async fn rest_token(&self, issuer: &Rut, base_url: Option<&str>) -> laravel::Result<Token> {
        match self.cached(TokenType::Rest, issuer).await? {
            Some(token) => Ok(token),
            None => self.renew(TokenType::Rest, issuer, base_url, None).await,
        }
    }

    /// Replaces the cached REST token with a new one.
    ///
    /// # Errors
    ///
    /// Returns what [`rest_token`](Self::rest_token) returns.
    pub async fn refresh_rest(
        &self,
        issuer: &Rut,
        base_url: Option<&str>,
    ) -> laravel::Result<Token> {
        let rejected = self.cached(TokenType::Rest, issuer).await?;

        self.renew(TokenType::Rest, issuer, base_url, rejected)
            .await
    }

    /// Returns the stored token that can still be used, extending its stay in the cache.
    ///
    /// # Errors
    ///
    /// Returns the failure of the cache.
    async fn cached(&self, kind: TokenType, issuer: &Rut) -> laravel::Result<Option<Token>> {
        let store = store()?;
        let key = key(kind, issuer);
        let Some(token) = store.get::<Token>(&key).await? else {
            return Ok(None);
        };

        let remaining = token.expires_at - laravel::now().timestamp().as_second();
        let near_expiry = kind == TokenType::Rest && remaining <= REST_REFRESH_THRESHOLD;

        if token.is_expired() || near_expiry {
            return Ok(None);
        }

        store.touch(&key, Duration::from_secs(ttl(kind)?)).await?;

        Ok(Some(token))
    }

    /// Authenticates under the lock and stores the token, unless a worker that held the lock
    /// meanwhile stored one other than `rejected`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::TokenTtl`] before SII is contacted, the failure of authenticating, and
    /// the lock timeout.
    async fn renew(
        &self,
        kind: TokenType,
        issuer: &Rut,
        base_url: Option<&str>,
        rejected: Option<Token>,
    ) -> laravel::Result<Token> {
        let lifetime = ttl(kind)?;
        let store = store()?;
        let key = key(kind, issuer);
        let lock_time = Duration::from_secs(LOCK_SECONDS);

        store
            .lock(&format!("{key}|lock"), lock_time)
            .block(lock_time)
            .get(async || {
                if let Some(current) = self.cached(kind, issuer).await?
                    && rejected.as_ref() != Some(&current)
                {
                    return Ok(current);
                }

                store.forget(&key).await?;

                let value = match kind {
                    TokenType::Soap => SoapGateway.authenticate(issuer, base_url).await?,
                    TokenType::Rest => RestAuthGateway.fetch_token(issuer, base_url).await?,
                };
                let expires_at = laravel::now()
                    .timestamp()
                    .as_second()
                    .saturating_add_unsigned(lifetime);
                let token = Token::new(value, expires_at);

                store
                    .put(&key, &token, Duration::from_secs(lifetime))
                    .await?;

                Ok(token)
            })
            .await
    }
}

/// Returns the configured token lifetime, which SOAP and REST share.
///
/// # Errors
///
/// Returns [`DteError::TokenTtl`] above one hour.
fn ttl(kind: TokenType) -> Result<u64, DteError> {
    let ttl = laravel::config().section::<DteConfig>().soap.token_ttl;

    if ttl > MAX_TTL {
        return Err(DteError::TokenTtl {
            service: kind.value().to_ascii_uppercase(),
            ttl,
        });
    }

    Ok(ttl)
}

/// Returns the cache key of a token.
fn key(kind: TokenType, issuer: &Rut) -> String {
    let config = laravel::config();
    let prefix = &config.section::<DteConfig>().cache.prefix;

    format!(
        "{prefix}|{}_token|business:{}",
        kind.value(),
        issuer.format_raw()
    )
}

/// Returns the configured cache store, or the default one of the application.
///
/// # Errors
///
/// Returns the failure of creating the store.
fn store() -> laravel::Result<Repository> {
    match &laravel::config().section::<DteConfig>().cache.store {
        Some(name) => cache::store(name),
        None => cache::manager().default_store(),
    }
}
