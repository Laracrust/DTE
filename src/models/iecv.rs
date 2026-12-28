//! A sales or purchase book.

use laracrust_rut::Rut;
use laravel::db::{Condition, Json};
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::civil::Date;
use laravel::time::{Timestamp, ToSpan};
use serde_json::Value;

use super::{SiiDte, shared::company_rut};
use crate::enums::{IecvStatus, IecvType};

/// The monthly book of sales or purchases sent to SII (IECV).
#[model]
pub struct SiiIecv {
    /// Row key.
    pub id: i64,
    /// Company the book belongs to.
    #[embed]
    pub issuer: Rut,
    /// Person that sends it.
    #[embed]
    pub sender: Rut,
    /// Sales or purchases.
    #[column("type")]
    pub kind: IecvType,
    /// Tax period as `YYYY-MM`.
    pub period: String,
    /// Date of the SII resolution.
    pub resolution_date: Date,
    /// Number of the SII resolution.
    pub resolution_number: u32,
    /// Signed XML; empty until built.
    pub xml: Option<String>,
    /// SII tracking number.
    pub track_id: Option<String>,
    /// Upload status.
    #[default]
    pub status: IecvStatus,
    /// Errors SII reported.
    pub errors: Option<Json<Value>>,
    /// When it was uploaded.
    pub uploaded_at: Option<Timestamp>,
    /// When SII accepted it.
    pub accepted_at: Option<Timestamp>,
    /// When SII rejected it.
    pub rejected_at: Option<Timestamp>,
    /// When to ask SII next.
    pub poll_at: Option<Timestamp>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// Documents filed in it.
    #[has_many]
    pub dtes: HasMany<SiiDte>,
}

status_model!(SiiIecv, IecvStatus);

/// Builds [`SiiIecv`] rows for tests and seeders.
#[factory(SiiIecv)]
pub struct SiiIecvFactory;

impl SiiIecvFactory {
    /// A pending sales book of last month.
    fn definition(_fake: &mut Faker) -> impl IntoCreate<SiiIecv> {
        let today = laravel::now().date();

        create!(SiiIecv {
            issuer: company_rut(),
            sender: company_rut(),
            kind: IecvType::Sales,
            period: today
                .saturating_sub(1.month())
                .strftime("%Y-%m")
                .to_string(),
            resolution_date: today.saturating_sub(30.days()),
            resolution_number: 12_345,
            xml: Some("<LibroCompraVenta/>".to_owned()),
            status: IecvStatus::Pending,
        })
    }

    /// Uploaded with a track id and due for a poll.
    #[must_use]
    pub fn uploaded(self, track_id: impl Into<String>) -> Self {
        let track_id = track_id.into();

        self.state(move |book, _| {
            book.track_id(Some(track_id.clone()))
                .status(IecvStatus::Uploaded)
                .poll_at(laravel::now())
                .uploaded_at(laravel::now())
        })
    }
}

impl SiiIecv {
    /// Matches books waiting to be processed.
    pub fn where_pending() -> Condition {
        Self::where_status(IecvStatus::Pending)
    }

    /// Matches accepted books.
    pub fn where_accepted() -> Condition {
        Self::where_status(IecvStatus::Accepted)
    }
}
