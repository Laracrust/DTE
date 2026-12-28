use std::fmt;

use serde::{Deserialize, Serialize};

/// A session token of SII and when it stops being usable.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    /// The token itself; keep it out of logs.
    pub value: String,
    /// Unix time it expires at; `0` means already expired.
    pub expires_at: i64,
}

impl Token {
    /// Creates a token that expires at a Unix time.
    #[must_use]
    pub fn new(value: impl Into<String>, expires_at: i64) -> Self {
        Self {
            value: value.into(),
            expires_at,
        }
    }

    /// Returns whether it can no longer be used, by the application clock.
    #[must_use]
    pub fn is_expired(&self) -> bool {
        self.expires_at == 0 || laravel::now().timestamp().as_second() >= self.expires_at
    }

    /// The negation of [`is_expired`](Self::is_expired).
    #[must_use]
    pub fn is_not_expired(&self) -> bool {
        !self.is_expired()
    }
}

impl fmt::Debug for Token {
    /// Writes the expiry and hides the token.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Token")
            .field("value", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}
