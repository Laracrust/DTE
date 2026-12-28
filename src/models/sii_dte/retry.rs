//! Trying a stored document again with its builder.

use crate::builders::{DocumentBuilder, DocumentKind};
use crate::models::SiiDte;

impl SiiDte {
    /// A builder filled with what is stored, which rewrites this row when built.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NoRetry`](crate::DteError::NoRetry) when `K` is not the kind of this
    /// document and [`DteError::MissingPayload`](crate::DteError::MissingPayload) without a
    /// payload.
    pub async fn retry<K: DocumentKind>(&self) -> laravel::Result<DocumentBuilder<K>> {
        DocumentBuilder::hydrate(self).await
    }

    /// Changes the builder of [`retry`](Self::retry), builds it and queues its compilation.
    ///
    /// # Errors
    ///
    /// Those of [`retry`](Self::retry) and of [`DocumentBuilder::build`].
    pub async fn retry_using<K: DocumentKind>(
        &self,
        change: impl FnOnce(DocumentBuilder<K>) -> DocumentBuilder<K>,
    ) -> laravel::Result<SiiDte> {
        change(self.retry().await?).build().await
    }
}
