//! An interchange email.

use laravel::db::Json;
use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde_json::Value;

use super::{SiiDteEnvelope, SiiInboundDocument};

/// One email sent to or received from a taxpayer.
#[model]
pub struct SiiInterchangeLog {
    /// Row key.
    pub id: i64,
    /// Envelope it carries.
    pub sii_dte_envelope_id: Option<i64>,
    /// Message identifier.
    pub message_id: Option<String>,
    /// `inbound` or `outbound`.
    pub direction: String,
    /// Kind of message.
    #[column("type")]
    pub kind: String,
    /// Sending address.
    pub sender: String,
    /// Receiving address.
    pub recipient: String,
    /// Subject.
    pub subject: Option<String>,
    /// The whole message.
    pub raw_email: Option<String>,
    /// The XML answered with.
    pub response_xml: Option<String>,
    /// Extra data.
    pub data: Option<Json<Value>>,
    /// When it was processed.
    pub processed_at: Option<Timestamp>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The envelope.
    #[belongs_to(foreign_key = "sii_dte_envelope_id")]
    pub envelope: BelongsTo<Option<SiiDteEnvelope>>,
    /// Documents it brought.
    #[has_many]
    pub inbound_documents: HasMany<SiiInboundDocument>,
}

/// Builds [`SiiInterchangeLog`] rows for tests and seeders.
#[factory(SiiInterchangeLog)]
pub struct SiiInterchangeLogFactory;

impl SiiInterchangeLogFactory {
    /// An unprocessed inbound email.
    fn definition(fake: &mut Faker) -> impl IntoCreate<SiiInterchangeLog> {
        create!(SiiInterchangeLog {
            message_id: Some(fake.uuid().to_string()),
            direction: "inbound",
            kind: "email",
            sender: fake.email(),
            recipient: fake.email(),
            subject: Some("DTE interchange".to_owned()),
            data: Some(Json(Value::Array(Vec::new()))),
        })
    }
}
