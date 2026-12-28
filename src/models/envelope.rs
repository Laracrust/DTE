//! An envelope of documents uploaded to SII together.

use laracrust_rut::Rut;
use laravel::db::{Condition, Json};
use laravel::model::{Faker, HasMany, HasManyThrough, HasOne, IntoCreate, create, factory, model};
use laravel::time::civil::Date;
use laravel::time::{Timestamp, ToSpan};
use serde_json::Value;

use super::sii_dte::filled;
use super::{SiiDte, SiiDteEnvelopePayload, SiiDtePayload, SiiInterchangeLog, shared::company_rut};
use crate::enums::EnvelopeStatus;

/// An `EnvioDTE` or `EnvioBOLETA` and its status at SII.
#[model]
pub struct SiiDteEnvelope {
    /// Row key.
    pub id: i64,
    /// Company that issues the documents.
    #[embed]
    pub issuer: Rut,
    /// Person that sends the envelope.
    #[embed]
    pub sender: Rut,
    /// `dte` or `boleta`.
    #[column("type")]
    pub kind: String,
    /// SII tracking number.
    pub track_id: Option<String>,
    /// Date of the SII resolution.
    pub resolution_date: Date,
    /// Number of the SII resolution.
    pub resolution_number: u32,
    /// Upload status.
    #[default]
    pub status: EnvelopeStatus,
    /// When it was uploaded.
    pub uploaded_at: Option<Timestamp>,
    /// When SII accepted it.
    pub accepted_at: Option<Timestamp>,
    /// Repairs SII reported.
    pub repairs: Option<Json<Value>>,
    /// When SII rejected it.
    pub rejected_at: Option<Timestamp>,
    /// When to ask SII next.
    pub poll_at: Option<Timestamp>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The XML and SII's answer.
    #[has_one]
    pub payload: HasOne<Option<SiiDteEnvelopePayload>>,
    /// Documents inside.
    #[has_many]
    pub dtes: HasMany<SiiDte>,
    /// Payloads of the documents inside.
    #[has_many_through(SiiDteEnvelope::dtes, SiiDte::payload)]
    pub dte_payloads: HasManyThrough<SiiDtePayload>,
    /// Emails about it.
    #[has_many]
    pub interchange_logs: HasMany<SiiInterchangeLog>,
}

status_model!(SiiDteEnvelope, EnvelopeStatus);

/// Builds [`SiiDteEnvelope`] rows for tests and seeders.
#[factory(SiiDteEnvelope)]
pub struct SiiDteEnvelopeFactory;

impl SiiDteEnvelopeFactory {
    /// A pending invoice envelope.
    fn definition(_fake: &mut Faker) -> impl IntoCreate<SiiDteEnvelope> {
        create!(SiiDteEnvelope {
            issuer: company_rut(),
            sender: company_rut(),
            kind: "dte",
            resolution_date: laravel::now().date().saturating_sub(30.days()),
            resolution_number: 12_345,
            status: EnvelopeStatus::Pending,
        })
    }
}

impl SiiDteEnvelope {
    /// Whether it carries receipts.
    #[must_use]
    pub fn is_receipt(&self) -> bool {
        self.kind == "boleta"
    }

    /// Whether SII accepted it and reported repairs.
    #[must_use]
    pub fn is_accepted_with_repairs(&self) -> bool {
        self.status == EnvelopeStatus::Accepted && filled(&self.repairs)
    }

    /// Matches envelopes with repairs.
    pub fn has_repairs() -> Condition {
        Self::repairs.is_not_null()
    }

    /// Matches envelopes without repairs.
    pub fn lacks_repairs() -> Condition {
        Self::repairs.is_null()
    }

    /// Matches envelopes waiting to be processed.
    pub fn where_pending() -> Condition {
        Self::where_status(EnvelopeStatus::Pending)
    }

    /// Matches accepted envelopes.
    pub fn where_accepted() -> Condition {
        Self::where_status(EnvelopeStatus::Accepted)
    }
}
