//! The XML of a received document.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use super::SiiInboundDocument;

/// The XML a supplier sent.
#[model]
pub struct SiiInboundDocumentPayload {
    /// Row key.
    pub id: i64,
    /// Document it belongs to.
    pub sii_inbound_document_id: i64,
    /// XML as UTF-8 text.
    pub xml: Option<String>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The document.
    #[belongs_to(foreign_key = "sii_inbound_document_id")]
    pub inbound_document: BelongsTo<SiiInboundDocument>,
}

/// Builds [`SiiInboundDocumentPayload`] rows for tests and seeders.
#[factory(SiiInboundDocumentPayload)]
pub struct SiiInboundDocumentPayloadFactory;

impl SiiInboundDocumentPayloadFactory {
    /// A placeholder XML under a new document.
    fn definition(_fake: &mut Faker) -> impl IntoCreate<SiiInboundDocumentPayload> {
        create!(SiiInboundDocumentPayload {
            inbound_document: SiiInboundDocument::factory(),
            xml: Some("<DTE/>".to_owned()),
        })
    }
}
