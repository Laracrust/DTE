//! A folio authorization file (CAF) and the range it grants.

use std::fmt;

use laracrust_rut::Rut;
use laravel::db::{Condition, Json};
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::civil::Date;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use super::{SiiDte, shared::company_rut};
use crate::enums::DteType;

/// The CAF XML. It holds the private key that stamps documents, so `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, laravel::Newtype)]
pub struct CafXml(pub String);

impl fmt::Debug for CafXml {
    /// Writes only that a CAF is there.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CafXml([redacted])")
    }
}

/// A folio range SII authorized for one issuer and document type.
///
/// Allocation and annulment live in the CAF module; this model keeps the columns.
#[model]
pub struct SiiCaf {
    /// Row key.
    pub id: i64,
    /// Company that owns the range.
    #[embed]
    pub issuer: Rut,
    /// SII code of the document type.
    pub document_type: u8,
    /// First folio.
    pub folio_from: u32,
    /// Last folio.
    pub folio_to: u32,
    /// Next folio to hand out.
    pub folio_current: u32,
    /// Annulled ranges as `[from, to]` pairs.
    pub folio_annuled: Option<Json<Vec<[u32; 2]>>>,
    /// Date SII authorized it.
    pub authorized_on: Date,
    /// Date it expires.
    pub expires_on: Option<Date>,
    /// When the last folio was used.
    pub depleted_at: Option<Timestamp>,
    /// The file, private key included; never serialized.
    #[serde(skip_serializing)]
    pub xml: CafXml,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// Documents that took folios from it.
    #[has_many]
    pub dtes: HasMany<SiiDte>,
}

/// Builds [`SiiCaf`] rows for tests and seeders.
#[factory(SiiCaf)]
pub struct SiiCafFactory;

impl SiiCafFactory {
    /// A range of 100 invoice folios authorized in the last year.
    fn definition(fake: &mut Faker) -> impl IntoCreate<SiiCaf> {
        let folio: u32 = fake.number(1..=900_000);

        create!(SiiCaf {
            issuer: company_rut(),
            document_type: DteType::Invoice.code() as u8,
            folio_from: folio,
            folio_to: folio + 99,
            folio_current: folio,
            authorized_on: fake.past_date(365.days()),
            expires_on: Some(fake.future_date(1.year())),
            xml: CafXml("<AUTORIZACION/>".to_owned()),
        })
    }

    /// A range of 100 folios with none left.
    #[must_use]
    pub fn depleted(self) -> Self {
        self.state(|caf, fake| {
            let folio: u32 = fake.number(1..=900_000);

            caf.folio_from(folio)
                .folio_to(folio + 99)
                .folio_current(folio + 99)
                .depleted_at(laravel::now())
        })
    }
}

impl SiiCaf {
    /// The date six months after authorization, when SII stops accepting its folios.
    #[must_use]
    pub fn expired_at(&self) -> Date {
        self.authorized_on.saturating_add(6.months())
    }

    /// Saves it as having no folios left.
    ///
    /// # Errors
    ///
    /// Fails when the row can't be written.
    pub async fn mark_as_depleted(&mut self) -> laravel::Result<()> {
        laravel::model::update!(self {
            depleted_at: Some(laravel::now().timestamp())
        })
        .await?;

        Ok(())
    }

    /// Saves it as having folios again.
    ///
    /// # Errors
    ///
    /// Fails when the row can't be written.
    pub async fn mark_as_not_depleted(&mut self) -> laravel::Result<()> {
        laravel::model::update!(self {
            depleted_at: None::<Timestamp>
        })
        .await?;

        Ok(())
    }

    /// Matches ranges of the same issuer and type that share a folio with `from..=to`.
    pub fn collides_with(rut: &Rut, document_type: DteType, from: u32, to: u32) -> Condition {
        Self::issuer.eq(rut)
            & Self::document_type.eq(document_type.code() as u8)
            & Self::folio_from.le(to)
            & Self::folio_to.ge(from)
    }

    /// Matches ranges with no folios left.
    pub fn where_depleted() -> Condition {
        Self::depleted_at.is_not_null()
    }

    /// Matches ranges that still have folios.
    pub fn where_not_depleted() -> Condition {
        Self::depleted_at.is_null()
    }

    /// Matches ranges of one document type.
    pub fn where_document_type(document_type: DteType) -> Condition {
        Self::document_type.eq(document_type.code() as u8)
    }
}
