//! RUTs with a fixed meaning for SII.

use laracrust_rut::Rut;

string_enum! {
    /// A well-known RUT.
    #[derive(Default)]
    SiiRut {
        /// Placeholder company for tests.
        #[default]
        Dummy = "76.123.456-0",
        /// SII itself.
        Sii = "60.803.000-K",
        /// The anonymous final consumer of a receipt.
        Consumer = "66.666.666-6",
        /// A foreign receiver.
        Foreign = "55.555.555-5",
        /// A receiver without RUT.
        Unregistered = "44.444.444-4",
    }
}

impl SiiRut {
    /// Returns the RUT.
    #[must_use]
    pub fn to_rut(self) -> Rut {
        let (number, digit) = match self {
            Self::Dummy => (76_123_456, '0'),
            Self::Sii => (60_803_000, 'K'),
            Self::Consumer => (66_666_666, '6'),
            Self::Foreign => (55_555_555, '5'),
            Self::Unregistered => (44_444_444, '4'),
        };

        Rut::new(number, digit)
    }

    /// Returns the RUT as `76123456-0`.
    #[must_use]
    pub fn format_basic(self) -> String {
        self.to_rut().format_basic()
    }

    /// Returns the RUT as `761234560`.
    #[must_use]
    pub fn format_raw(self) -> String {
        self.to_rut().format_raw()
    }

    /// Returns the RUT in the application's configured format.
    #[must_use]
    pub fn format(self) -> String {
        self.to_rut().format()
    }
}
