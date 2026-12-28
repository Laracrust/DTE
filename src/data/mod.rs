//! The values documents are built from, serialized with the same keys the PHP package uses.
//!
//! Each type is made with `new`, completed with consuming setters, and checked with `validate`.
//! Serializing one gives the PHP `toArray()` shape.

use laracrust_rut::Rut;
use laravel::time::civil::{Date, DateTime};
use laravel::validation::InvalidInput;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::validation::rules::{self, Rules};

mod cession;
mod company;
mod global_modifier;
mod iecv_track_status;
mod issuer;
mod item;
mod mail;
mod payment_term;
mod pdf;
mod rcv_record;
mod receiver;
mod reference;
mod taxes;
mod token;
mod track_status;
mod transport;

pub use cession::CessionData;
pub use company::CompanyData;
pub use global_modifier::GlobalModifierData;
pub use iecv_track_status::IecvTrackStatus;
pub use issuer::{ActivityCode, IssuerData};
pub use item::Item;
pub use mail::{InboundEmailData, MimeMessage, MimePart};
pub use payment_term::PaymentTermData;
pub use pdf::PdfData;
pub use rcv_record::RcvRecord;
pub use receiver::ReceiverData;
pub use reference::{ReferenceData, ReferenceDocumentType};
pub use taxes::Taxes;
pub use token::Token;
pub use track_status::TrackStatus;
pub use transport::TransportData;

/// Largest magnitude a float holds as an exact whole number.
const MAX_EXACT_WHOLE: f64 = 9_007_199_254_740_992.0;

/// Writes a float the way PHP's `json_encode` does: whole values without `.0`.
///
/// # Errors
///
/// Returns the serializer's error.
pub fn serialize_number<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && value.abs() < MAX_EXACT_WHOLE {
        return serializer.serialize_i64(*value as i64);
    }

    serializer.serialize_f64(*value)
}

/// [`serialize_number`] for an optional value.
fn serialize_optional_number<S: Serializer>(
    value: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => serialize_number(value, serializer),
        None => serializer.serialize_none(),
    }
}

/// Writes a RUT as `761234560`.
fn serialize_rut<S: Serializer>(rut: &Rut, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&rut.format_raw())
}

/// [`serialize_rut`] for an optional value.
fn serialize_optional_rut<S: Serializer>(
    rut: &Option<Rut>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    rut.as_ref().map(Rut::format_raw).serialize(serializer)
}

/// Writes a moment as `2026-12-28 14:30:00`.
fn serialize_moment<S: Serializer>(
    moment: &Option<DateTime>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    moment
        .map(|moment| moment.strftime("%Y-%m-%d %H:%M:%S").to_string())
        .serialize(serializer)
}

/// Reads a RUT, giving `None` for anything that is not one, as PHP does.
fn lenient_rut<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Rut>, D::Error> {
    let value = Value::deserialize(deserializer)?;

    Ok(value.as_str().and_then(|text| Rut::parse(text).ok()))
}

/// Reads a calendar date, giving `None` for anything that is not one, as PHP does.
fn lenient_date<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Date>, D::Error> {
    let value = Value::deserialize(deserializer)?;

    Ok(value.as_str().and_then(|text| text.parse().ok()))
}

/// Reads a date and time, giving `None` for anything that is not one, as PHP does.
fn lenient_moment<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<DateTime>, D::Error> {
    let value = Value::deserialize(deserializer)?;

    Ok(value.as_str().and_then(|text| text.parse().ok()))
}

/// Returns the serialized form of a data type, the shape the constraint tables read.
fn to_value(data: &impl Serialize) -> Result<Value, InvalidInput> {
    serde_json::to_value(data).map_err(|error| InvalidInput::new().with("data", error.to_string()))
}

/// Checks a data type against its constraint table.
fn validate_with(data: &impl Serialize, table: Rules) -> Result<(), InvalidInput> {
    rules::check(&to_value(data)?, table)
}
