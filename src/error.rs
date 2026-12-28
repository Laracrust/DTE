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

    /// The period or a document was already filed in a book. PHP `LogicException`.
    #[error("{0}")]
    #[status(409)]
    BookFiled(String),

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

    /// A builder input is not acceptable. PHP `InvalidArgumentException` or `OverflowException`.
    #[error("{0}")]
    #[status(422)]
    InvalidInput(String),

    /// The document has no receiver.
    #[error("The DTE receiver has not been configured.")]
    #[status(422)]
    MissingReceiver,

    /// The document has no lines.
    #[error("The DTE must contain at least one item.")]
    #[status(422)]
    NoItems,

    /// A total is below zero.
    #[error("The DTE totals cannot be negative.")]
    #[status(422)]
    NegativeTotals,

    /// The receiver lacks the business data SII asks of a company.
    #[error("B2B documents require a receiver with a business activity, address, and commune.")]
    #[status(422)]
    IncompleteReceiver,

    /// An affected invoice holds only exempt lines.
    #[error("An invoice containing only exempt items must use document type 34.")]
    #[status(422)]
    ExemptItemsOnly,

    /// A receipt holds an exempt line.
    #[error("Electronic receipt type 39 cannot contain exempt items.")]
    #[status(422)]
    ExemptReceiptItems,

    /// A note refers to nothing.
    #[error("A {0} must contain at least one reference.")]
    #[status(422)]
    MissingReference(&'static str),

    /// The invoice already has an annulment credit note.
    #[error("The invoice [Folio {0}] already has an accepted or pending annulment credit note.")]
    #[status(409)]
    AlreadyAnnulled(String),

    /// A builder of another kind was asked for.
    #[error("DTE type [{0}] does not support retry with this builder.")]
    #[status(422)]
    NoRetry(u8),

    /// The correction does not apply to this kind of document.
    #[error("{0}")]
    #[status(422)]
    UnsupportedCorrection(String),

    /// The document belongs to an envelope.
    #[error("The DTE [{dte}] already belongs to envelope [{envelope}].")]
    #[status(409)]
    AlreadyInEnvelope {
        /// Document key.
        dte: i64,
        /// Envelope key.
        envelope: i64,
    },

    /// The document is in a final state.
    #[error("The DTE [{dte}] is in a terminal state [{status}] and cannot be sent.{hint}")]
    #[status(409)]
    TerminalDocument {
        /// Document key.
        dte: i64,
        /// Its status.
        status: &'static str,
        /// What to do instead.
        hint: &'static str,
    },

    /// A draft cannot be sent.
    #[error("The DTE [{0}] is a draft and cannot be sent. Build it with build() first.")]
    #[status(409)]
    DraftNotSendable(i64),

    /// The document could not be compiled.
    #[error("The DTE [{0}] is not compiled and cannot be sent.")]
    #[status(409)]
    NotCompiled(i64),

    /// Another process is compiling the document.
    #[error("The DTE document is already being processed.")]
    #[status(409)]
    AlreadyProcessing,

    /// Only pending or building documents compile.
    #[error("Only pending or building DTE documents may be compiled.")]
    #[status(409)]
    NotCompilable,

    /// The document has no signed XML.
    #[error("The model does not contain an XML payload.")]
    #[status(404)]
    MissingXml,

    /// An envelope or its documents can't go through the step asked for. PHP `LogicException`.
    #[error("{0}")]
    #[status(409)]
    Envelope(String),

    /// Purging is refused outside local and certification.
    #[error("Purging is not permitted in the [{0}] environment.")]
    #[status(403)]
    PurgeRefused(&'static str),

    /// A stored document type code is not one SII defines.
    #[error("Unknown document type code [{0}].")]
    #[status(500)]
    UnknownDocumentType(u8),

    /// The interchange mailbox could not be read. The message never carries a credential.
    #[error("{0}")]
    Mailbox(String),

    /// An interchange message was refused.
    #[error("Inbound message refused: {0}")]
    Inbound(String),

    /// A received document cannot be answered.
    #[error("{0}")]
    Claim(String),

    /// The RCV register cannot be synchronized.
    #[error("{0}")]
    Rcv(String),

    /// No PDF renderer: the `pdf` feature is off and the application bound none.
    #[error("PDF rendering is unavailable: enable the `pdf` feature or bind a `PdfRenderer`.")]
    #[status(500)]
    PdfUnavailable,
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
