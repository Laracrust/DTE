//! Errors raised by the package.

use laravel::errors::Status;

use crate::xml::SignatureFailure;

/// A broken rule of the package.
///
/// Framework failures pass through [`laravel::Error`] instead. Messages keep the PHP text, in
/// English.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Status)]
pub enum DteError {
    /// The configured IVA rate is not a percentage.
    #[error("The dte.taxes.iva_rate configuration must be between 1 and 100. Got: {rate}")]
    #[status(500)]
    InvalidIvaRate {
        /// The configured value.
        rate: u32,
    },

    /// Production needs an explicit certificate password.
    #[error("No certificate password is configured.")]
    #[status(500)]
    MissingCertificatePassword,

    /// Nothing provides the issuer of a document.
    #[error("The registered Issuer resolver returned null.")]
    #[status(500)]
    MissingIssuer,

    /// Nothing provides the sender of a document.
    #[error("The registered Sender resolver returned null.")]
    #[status(500)]
    MissingSender,

    /// The XML cannot be read or does not have the shape the step needs.
    #[error("Invalid DTE XML: {0}")]
    #[status(422)]
    InvalidXml(String),

    /// An XML signature did not verify.
    #[error("Invalid DTE XML: {0}")]
    #[status(422)]
    InvalidSignature(#[from] SignatureFailure),

    /// The certificate or a private key cannot be used.
    #[error("{0}")]
    #[status(500)]
    Certificate(String),

    /// A document broke its XSD schema.
    #[error("XSD validation failed: {0}")]
    #[status(422)]
    SchemaViolation(String),

    /// A schema does not exist or cannot be compiled.
    #[error("XSD schema not found: {0}")]
    #[status(500)]
    MissingSchema(String),

    /// A folio annulment was refused. PHP `FolioAnnulmentException`.
    #[error("{0}")]
    #[status(409)]
    FolioAnnulment(String),

    /// No folio authorization covers the request. PHP `CafNotFoundException`.
    #[error("{0}")]
    #[status(404)]
    CafNotFound(String),

    /// The folio is outside the authorized range. PHP `FolioOutOfRangeException`.
    #[error("{0}")]
    #[status(422)]
    FolioOutOfRange(String),

    /// The folio is already used by a document. PHP `FolioAlreadyAllocatedException`.
    #[error("{0}")]
    #[status(409)]
    FolioAlreadyAllocated(String),

    /// The folio was annulled before. PHP `FolioAlreadyAnnuledException`.
    #[error("{0}")]
    #[status(409)]
    FolioAlreadyAnnulled(String),

    /// No folio is left to allocate. PHP `DepletionException`.
    #[error("{0}")]
    #[status(409)]
    CafDepleted(String),

    /// A file is not a usable folio authorization. PHP `InvalidArgumentException` of `CafParser`.
    #[error("{0}")]
    #[status(422)]
    InvalidCaf(String),

    /// The folios given to an annulment cannot be read. PHP `InvalidArgumentException`.
    #[error("{0}")]
    #[status(422)]
    InvalidFolios(String),

    /// SII did not hand out a seed. PHP `SiiSeedUnavailableException`.
    #[error("{0}")]
    #[status(503)]
    SeedUnavailable(String),

    /// SII refused to authenticate. PHP `SiiAuthenticationException`.
    #[error("{0}")]
    #[status(502)]
    Authentication(String),

    /// SII no longer accepts the token. PHP `TokenInvalidException`.
    #[error("{0}")]
    #[status(502)]
    TokenInvalid(String),

    /// A request to SII failed or its answer cannot be read.
    #[error("{0}")]
    #[status(502)]
    SiiRequest(String),

    /// SII refused an uploaded file.
    #[error("SII Upload rejected the envelope: {0}")]
    #[status(502)]
    UploadRejected(String),

    /// The environment has no SII address for the call.
    #[error("{0}")]
    #[status(500)]
    NoSiiEndpoint(String),

    /// The configured token lifetime is above what SII gives a token.
    #[error("{service} token TTL must not exceed 3600 seconds (SII token lifetime). Got: {ttl}")]
    #[status(500)]
    TokenTtl {
        /// `SOAP` or `REST`.
        service: String,
        /// The configured seconds.
        ttl: u64,
    },

    /// The documents of an envelope were claimed by someone else. PHP `PackClaimException`.
    #[error("{0}")]
    #[status(409)]
    PackClaim(String),

    /// A PDF417 setting is out of range, or the image cannot be written.
    #[error("{0}")]
    #[status(500)]
    InvalidBarcodeOption(String),

    /// The data does not fit a PDF417 barcode at the chosen settings.
    #[error("{0}")]
    #[status(422)]
    BarcodeLimits(String),

    /// The document has no readable TED. PHP `InvalidArgumentException` of `TedExtractor`.
    #[error("{0}")]
    #[status(422)]
    InvalidTed(String),

    /// A final SII status never changes. PHP `LogicException`.
    #[error("A terminal SII status cannot transition to another state.")]
    #[status(409)]
    TerminalStatus,

    /// Only drafts can be edited.
    #[error("Only draft documents can be modified.")]
    #[status(409)]
    NotDraft,

    /// The document has no payload row to work with.
    #[error("The DTE has no payload to calculate totals from.")]
    #[status(500)]
    MissingPayload,

    /// A stored document type code is not one SII defines.
    #[error("Unknown document type code [{0}].")]
    #[status(500)]
    UnknownDocumentType(u8),
}

impl DteError {
    /// Returns whether PHP would have caught this as a `FolioAnnulmentException`.
    #[must_use]
    pub fn is_folio_annulment(&self) -> bool {
        matches!(
            self,
            Self::FolioAnnulment(_)
                | Self::CafNotFound(_)
                | Self::FolioOutOfRange(_)
                | Self::FolioAlreadyAllocated(_)
                | Self::FolioAlreadyAnnulled(_)
        )
    }
}
