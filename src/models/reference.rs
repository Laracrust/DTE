//! A reference from a document to another.

use laravel::model::{BelongsTo, model};
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde_json::Value;

use super::SiiDte;
use crate::data::ReferenceDocumentType;

/// A `Referencia` of a document, linked to the target when it is one of ours.
#[model]
pub struct SiiDteReference {
    /// Row key.
    pub id: i64,
    /// Document that refers.
    pub sii_dte_id: i64,
    /// Document referred to.
    pub target_dte_id: Option<i64>,
    /// SII code; read it with [`SiiDteReference::kind`].
    pub document_type: String,
    /// Folio referred to.
    pub folio: Option<String>,
    /// Date of the referred document.
    pub date: Option<Date>,
    /// Why it refers.
    pub reason: Option<String>,
    /// 1 annuls, 2 corrects text, 3 corrects amounts.
    pub reference_code: Option<u8>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The referring document.
    #[belongs_to(foreign_key = "sii_dte_id")]
    pub dte: BelongsTo<SiiDte>,
    /// The referred document.
    #[belongs_to(foreign_key = "target_dte_id")]
    pub target_dte: BelongsTo<Option<SiiDte>>,
}

impl SiiDteReference {
    /// The kind of document referred to: a DTE code wins over the other reference codes; `None`
    /// for a code SII does not define.
    #[must_use]
    pub fn kind(&self) -> Option<ReferenceDocumentType> {
        serde_json::from_value(Value::String(self.document_type.clone())).ok()
    }
}
