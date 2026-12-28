use async_trait::async_trait;
use laracrust_rut::Rut;
use laravel::time::civil::Date;
use serde_json::{Map, Value};

use crate::casts::{HeaderTotals, PayloadBlocks};
use crate::enums::DteType;
use crate::models::SiiDte;

/// A validated document a builder is about to store.
#[derive(Debug, Clone)]
pub struct NewDocument {
    /// The stored document a hydrated builder rewrites; `None` creates one.
    pub existing: Option<SiiDte>,
    /// Whether it is stored as an editable draft.
    pub draft: bool,
    /// Who issues it.
    pub issuer: Rut,
    /// Who receives it.
    pub receiver: Rut,
    /// Kind of document.
    pub document_type: DteType,
    /// Issue date.
    pub issued_on: Date,
    /// Application data.
    pub metadata: Option<Map<String, Value>>,
    /// Amounts.
    pub totals: HeaderTotals,
    /// Whether the IVA is of common use.
    pub iva_common_use: bool,
    /// Payload blocks.
    pub blocks: PayloadBlocks,
}

/// Stores the documents the builders produce. Replace it with `singleton_as` to record them
/// instead, such as in a test.
#[async_trait]
pub trait DocumentStore: Send + Sync {
    /// Stores the document and returns its row.
    ///
    /// # Errors
    ///
    /// Returns the failure of storing it; nothing is left half written.
    async fn persist(&self, document: NewDocument) -> laravel::Result<SiiDte>;
}
