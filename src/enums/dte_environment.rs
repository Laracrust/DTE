//! Where the package operates, and the SII addresses of each place.

use laravel::config::app::Environment;

use crate::config::endpoints;

string_enum! {
    /// The operational environment of the package.
    #[derive(Default)]
    DteEnvironment {
        /// A developer's machine; SII is not contacted.
        #[default]
        Local = "local",
        /// The test suite; SII is not contacted.
        Testing = "testing",
        /// SII's certification servers (maullin).
        Certification = "certification",
        /// SII's production servers (palena).
        Production = "production",
    }
}

impl DteEnvironment {
    /// Resolves the configured `override_name`, falling back to the application environment.
    ///
    /// Any name other than `production`, `testing` and `certification` means
    /// [`Local`](Self::Local).
    #[must_use]
    pub fn resolve(override_name: Option<&str>, application: &Environment) -> Self {
        match override_name.unwrap_or_else(|| application.as_str()) {
            "production" => Self::Production,
            "testing" => Self::Testing,
            "certification" => Self::Certification,
            _ => Self::Local,
        }
    }

    /// Returns whether this is [`Production`](Self::Production).
    #[must_use]
    pub fn is_production(self) -> bool {
        self == Self::Production
    }

    /// Returns whether this is [`Testing`](Self::Testing).
    #[must_use]
    pub fn is_testing(self) -> bool {
        self == Self::Testing
    }

    /// Returns whether this is [`Local`](Self::Local).
    #[must_use]
    pub fn is_local(self) -> bool {
        self == Self::Local
    }

    /// Returns whether certification flows may run here: not in testing or production.
    #[must_use]
    pub fn is_allowed_on_certification(self) -> bool {
        !matches!(self, Self::Testing | Self::Production)
    }

    /// The negation of [`is_allowed_on_certification`](Self::is_allowed_on_certification).
    #[must_use]
    pub fn is_not_allowed_on_certification(self) -> bool {
        !self.is_allowed_on_certification()
    }

    /// Returns whether fake certificates and CAFs may be made and used.
    #[must_use]
    pub fn allows_fake_assets(self) -> bool {
        !self.is_production()
    }

    /// Returns the SOAP address, or `None` where SII is not contacted.
    #[must_use]
    pub fn soap_base_url(self) -> Option<&'static str> {
        self.pick(endpoints::SOAP_CERTIFICATION, endpoints::SOAP_PRODUCTION)
    }

    /// Returns the claim registry address, or `None` where SII is not contacted.
    #[must_use]
    pub fn reclamo_base_url(self) -> Option<&'static str> {
        self.pick(
            endpoints::RECLAMO_CERTIFICATION,
            endpoints::RECLAMO_PRODUCTION,
        )
    }

    /// Returns the REST authentication and query address, or `None` where SII is not contacted.
    #[must_use]
    pub fn rest_base_url(self) -> Option<&'static str> {
        self.pick(endpoints::REST_CERTIFICATION, endpoints::REST_PRODUCTION)
    }

    /// Returns the REST upload address, which SII serves from other hosts than the queries.
    #[must_use]
    pub fn rest_upload_base_url(self) -> Option<&'static str> {
        self.pick(
            endpoints::REST_UPLOAD_CERTIFICATION,
            endpoints::REST_UPLOAD_PRODUCTION,
        )
    }

    /// Chooses between the certification and the production address.
    fn pick(self, certification: &'static str, production: &'static str) -> Option<&'static str> {
        match self {
            Self::Certification => Some(certification),
            Self::Production => Some(production),
            Self::Local | Self::Testing => None,
        }
    }
}
