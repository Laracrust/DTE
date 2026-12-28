use laracrust_rut::Rut;
use laravel::time::civil::DateTime;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};

use super::{lenient_moment, lenient_rut, serialize_moment, serialize_optional_rut, validate_with};
use crate::validation::rules::TRANSPORT;

/// Transport details of goods on their way.
///
/// Reading a RUT or a moment that cannot be parsed gives `None`, as PHP does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransportData {
    /// Plate of the vehicle.
    pub vehicle_plate: Option<String>,
    /// Plate of the trailer.
    pub trailer_plate: Option<String>,
    /// RUT of the carrier.
    #[serde(
        serialize_with = "serialize_optional_rut",
        deserialize_with = "lenient_rut"
    )]
    pub carrier_rut: Option<Rut>,
    /// RUT of the driver.
    #[serde(
        serialize_with = "serialize_optional_rut",
        deserialize_with = "lenient_rut"
    )]
    pub driver_rut: Option<Rut>,
    /// Name of the driver.
    pub driver_name: Option<String>,
    /// Destination street address.
    pub destination_address: Option<String>,
    /// Destination commune.
    pub destination_commune: Option<String>,
    /// Destination city.
    pub destination_city: Option<String>,
    /// Departure.
    #[serde(
        serialize_with = "serialize_moment",
        deserialize_with = "lenient_moment"
    )]
    pub departure_at: Option<DateTime>,
    /// Arrival.
    #[serde(
        serialize_with = "serialize_moment",
        deserialize_with = "lenient_moment"
    )]
    pub arrival_at: Option<DateTime>,
}

impl TransportData {
    /// Creates empty transport details.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the plate of the vehicle.
    #[must_use]
    pub fn vehicle_plate(mut self, plate: impl Into<String>) -> Self {
        self.vehicle_plate = Some(plate.into());
        self
    }

    /// Sets the plate of the trailer.
    #[must_use]
    pub fn trailer_plate(mut self, plate: impl Into<String>) -> Self {
        self.trailer_plate = Some(plate.into());
        self
    }

    /// Sets the RUT of the carrier.
    #[must_use]
    pub fn carrier_rut(mut self, rut: Rut) -> Self {
        self.carrier_rut = Some(rut);
        self
    }

    /// Sets the RUT of the driver.
    #[must_use]
    pub fn driver_rut(mut self, rut: Rut) -> Self {
        self.driver_rut = Some(rut);
        self
    }

    /// Sets the name of the driver.
    #[must_use]
    pub fn driver_name(mut self, name: impl Into<String>) -> Self {
        self.driver_name = Some(name.into());
        self
    }

    /// Sets the destination street address.
    #[must_use]
    pub fn destination_address(mut self, address: impl Into<String>) -> Self {
        self.destination_address = Some(address.into());
        self
    }

    /// Sets the destination commune.
    #[must_use]
    pub fn destination_commune(mut self, commune: impl Into<String>) -> Self {
        self.destination_commune = Some(commune.into());
        self
    }

    /// Sets the destination city.
    #[must_use]
    pub fn destination_city(mut self, city: impl Into<String>) -> Self {
        self.destination_city = Some(city.into());
        self
    }

    /// Sets the departure.
    #[must_use]
    pub fn departure_at(mut self, moment: DateTime) -> Self {
        self.departure_at = Some(moment);
        self
    }

    /// Sets the arrival.
    #[must_use]
    pub fn arrival_at(mut self, moment: DateTime) -> Self {
        self.arrival_at = Some(moment);
        self
    }

    /// Checks the details against the SII limits.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by field.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        validate_with(self, TRANSPORT)
    }
}
