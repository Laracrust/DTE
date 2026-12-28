//! The XML of an envelope.

use laravel::db::Condition;
use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use super::SiiDteEnvelope;

/// The signed envelope XML and SII's answer.
#[model]
pub struct SiiDteEnvelopePayload {
    /// Row key.
    pub id: i64,
    /// Envelope it belongs to.
    pub sii_dte_envelope_id: i64,
    /// Signed XML as UTF-8 text.
    pub xml: String,
    /// SII's answer.
    pub sii_response: Option<String>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The envelope.
    #[belongs_to(foreign_key = "sii_dte_envelope_id")]
    pub envelope: BelongsTo<SiiDteEnvelope>,
}

/// Builds [`SiiDteEnvelopePayload`] rows for tests and seeders.
#[factory(SiiDteEnvelopePayload)]
pub struct SiiDteEnvelopePayloadFactory;

impl SiiDteEnvelopePayloadFactory {
    /// A placeholder XML under a new envelope.
    fn definition(_fake: &mut Faker) -> impl IntoCreate<SiiDteEnvelopePayload> {
        create!(SiiDteEnvelopePayload {
            envelope: SiiDteEnvelope::factory(),
            xml: "<EnvioDTE/>",
        })
    }
}

impl SiiDteEnvelopePayload {
    /// Matches payloads with an answer from SII.
    pub fn has_repairs() -> Condition {
        Self::sii_response.is_not_null()
    }

    /// Matches payloads without one.
    pub fn lacks_repairs() -> Condition {
        Self::sii_response.is_null()
    }
}
