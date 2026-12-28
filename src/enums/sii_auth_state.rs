//! Answers of the SII authentication service.

string_enum! {
    /// The state code SII returns when asked for a seed or token.
    SiiAuthState {
        /// Authenticated.
        Ok = "00",
        /// The seed could not be generated.
        SeedGenerationError = "-1",
        /// The seed database failed.
        SeedDatabaseError = "-2",
        /// The token is still pending.
        TokenPending = "12",
        /// The certificate was rejected.
        CertificateRejected = "-3",
        /// The XML could not be read.
        XmlIoError = "01",
        /// The XML is not well formed.
        XmlSaxError = "02",
        /// The signature element is missing.
        MissingSignature = "04",
        /// The signature does not verify.
        InvalidSignature = "05",
        /// The seed element is missing.
        MissingSemilla = "06",
        /// The certificate element is missing.
        CertificateNotFound = "11",
    }
}

impl SiiAuthState {
    /// Returns the states that mean the request itself was wrong.
    #[must_use]
    pub const fn client_errors() -> &'static [Self] {
        &[
            Self::XmlIoError,
            Self::XmlSaxError,
            Self::MissingSignature,
            Self::InvalidSignature,
            Self::MissingSemilla,
            Self::CertificateNotFound,
        ]
    }

    /// Returns the Spanish explanation of a client error.
    #[must_use]
    pub const fn gloss(self) -> &'static str {
        match self {
            Self::XmlIoError => "XML inv\u{e1}lido (IOException).",
            Self::XmlSaxError => {
                "XML inv\u{e1}lido (SAXException) \u{2014} verificar encoding UTF-8 / ISO-8859-1."
            }
            Self::MissingSignature => "Falta el tag <Signature> en la estructura XML.",
            Self::InvalidSignature => {
                "Firma inv\u{e1}lida \u{2014} revisar algoritmo RSA-SHA1 o canonicalizaci\u{f3}n C14N."
            }
            Self::MissingSemilla => "El elemento <Semilla> no existe en la estructura XML.",
            Self::CertificateNotFound => {
                "Certificado no encontrado \u{2014} incluir el tag <X509Certificate> completo."
            }
            _ => "Error desconocido.",
        }
    }
}
