//! A document a supplier sent.

use laracrust_rut::Rut;
use laravel::db::Condition;
use laravel::model::{BelongsTo, Faker, HasOne, IntoCreate, create, factory, model};
use laravel::time::civil::Date;
use laravel::time::{Timestamp, ToSpan};

use super::{SiiInboundDocumentPayload, SiiInterchangeLog, shared::company_rut};
use crate::enums::{DteType, InboundDteStatus};

/// A document received from another taxpayer. Claims are added by the claims module.
#[model]
pub struct SiiInboundDocument {
    /// Row key.
    pub id: i64,
    /// Email that brought it.
    pub sii_interchange_log_id: Option<i64>,
    /// Supplier.
    #[embed]
    pub issuer: Rut,
    /// Company that received it.
    #[embed]
    pub receiver: Rut,
    /// SII code of the kind of document.
    pub document_type: u8,
    /// Folio.
    pub folio: u32,
    /// Issue date.
    pub issued_on: Date,
    /// Total.
    pub amount_total: i64,
    /// Processing status.
    #[default]
    pub status: InboundDteStatus,
    /// Claim registered at SII.
    pub claim_status: Option<String>,
    /// When it arrived.
    pub received_at: Option<Timestamp>,
    /// When its signature was checked.
    pub validated_at: Option<Timestamp>,
    /// When the claim was made.
    pub claimed_at: Option<Timestamp>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The email.
    #[belongs_to(foreign_key = "sii_interchange_log_id")]
    pub interchange_log: BelongsTo<Option<SiiInterchangeLog>>,
    /// The XML.
    #[has_one]
    pub payload: HasOne<Option<SiiInboundDocumentPayload>>,
}

status_model!(SiiInboundDocument, InboundDteStatus);

/// Builds [`SiiInboundDocument`] rows for tests and seeders.
#[factory(SiiInboundDocument)]
pub struct SiiInboundDocumentFactory;

impl SiiInboundDocumentFactory {
    /// A received invoice.
    fn definition(fake: &mut Faker) -> impl IntoCreate<SiiInboundDocument> {
        create!(SiiInboundDocument {
            issuer: company_rut(),
            receiver: company_rut(),
            document_type: DteType::Invoice.code() as u8,
            folio: fake.unique().number::<u32>(1..=999_999_999),
            issued_on: fake.past_date(30.days()),
            amount_total: fake.number::<i64>(1000..=1_000_000),
            status: InboundDteStatus::Received,
        })
    }
}

impl SiiInboundDocument {
    /// Matches documents of one kind.
    pub fn where_document_type(document_type: DteType) -> Condition {
        Self::document_type.eq(document_type.code() as u8)
    }
}
