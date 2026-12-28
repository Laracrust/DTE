//! A cession of an invoice.

use laracrust_rut::Rut;
use laravel::db::{Condition, Json};
use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use laravel::time::ToSpan;
use laravel::time::civil::Date;
use serde_json::Value;

use super::{SiiDte, shared::company_rut};
use crate::enums::AecStatus;

/// The transfer of an invoice to an assignee (AEC).
#[model]
pub struct SiiAecCession {
    /// Row key.
    pub id: i64,
    /// Invoice ceded.
    pub sii_dte_id: i64,
    /// Position of this cession for the invoice.
    #[default]
    pub cession_number: u32,
    /// Who receives the credit.
    #[embed]
    pub assignee: Rut,
    /// Amount ceded.
    pub amount_total: i64,
    /// Last due date.
    pub last_due_on: Date,
    /// Conditions.
    pub terms: Option<String>,
    /// Extra data of the request.
    pub data: Option<Json<Value>>,
    /// Signed AEC.
    pub xml: Option<String>,
    /// SII tracking number.
    pub track_id: Option<String>,
    /// Upload status.
    #[default]
    pub status: AecStatus,
    /// When it was uploaded.
    pub submitted_at: Option<Timestamp>,
    /// When SII accepted it.
    pub accepted_at: Option<Timestamp>,
    /// When SII rejected it.
    pub rejected_at: Option<Timestamp>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The invoice.
    #[belongs_to(foreign_key = "sii_dte_id")]
    pub dte: BelongsTo<SiiDte>,
}

status_model!(SiiAecCession, AecStatus);

/// Builds [`SiiAecCession`] rows for tests and seeders.
#[factory(SiiAecCession)]
pub struct SiiAecCessionFactory;

impl SiiAecCessionFactory {
    /// A pending first cession of a new document.
    fn definition(fake: &mut Faker) -> impl IntoCreate<SiiAecCession> {
        create!(SiiAecCession {
            dte: SiiDte::factory(),
            cession_number: 1,
            assignee: company_rut(),
            amount_total: fake.number::<i64>(1000..=1_000_000),
            last_due_on: fake.future_date(1.year()),
            status: AecStatus::Pending,
        })
    }
}

impl SiiAecCession {
    /// Matches cessions waiting to be processed.
    pub fn where_pending() -> Condition {
        Self::where_status(AecStatus::Pending)
    }

    /// Matches accepted cessions.
    pub fn where_accepted() -> Condition {
        Self::where_status(AecStatus::Accepted)
    }
}
