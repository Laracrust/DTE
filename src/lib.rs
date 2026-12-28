//! Comply with SII, the Chilean tax authority, within your Laravel Rust application.
//!
//! Register [`DteServiceProvider`] and describe your company in [`DteConfig`].
//!
//! ```no_run
//! use laracrust_dte::{CompanyData, DteConfig, DteServiceProvider, IssuerData, Rut};
//! use laravel::Application;
//!
//! Application::configure()
//!     .with_providers(|providers| {
//!         providers.add(DteServiceProvider);
//!     })
//!     .with_config(|config, _| {
//!         let issuer = IssuerData::new(Rut::from_num(76_123_456), "Helados S.A.")
//!             .activity("Food")
//!             .activity_code("463020")
//!             .address("Main 1")
//!             .commune("Santiago")
//!             .resolution("2026-01-01", 0);
//!
//!         config.section_mut::<DteConfig>().company = Some(CompanyData::new(issuer));
//!     });
//! ```

pub mod aec;
pub mod builders;
pub mod caf;
pub mod casts;
pub mod certificate;
pub mod claims;
pub mod commands;
pub mod config;
pub mod contracts;
pub mod data;
pub mod encoding;
pub mod enums;
pub mod envelopes;
pub mod error;
pub mod events;
pub mod gateways;
pub mod iecv;
pub mod inbound;
pub mod jobs;
pub mod lifecycle;
pub mod mail;
pub mod mailbox;
pub mod models;
pub mod pdf;
pub mod provider;
pub mod rcv;
pub mod testing;
pub mod validation;
pub mod xml;

use std::future::Future;
use std::pin::Pin;

pub use aec::AecCessionBuilder;
pub use builders::{
    CorrectionTarget, CreditNoteBuilder, DebitNoteBuilder, DispatchGuideBuilder, DocumentBuilder,
    DocumentKind, InvoiceBuilder, InvoiceLiquidationBuilder, NoteKind, PurchaseInvoiceBuilder,
    ReceiptBuilder,
};
pub use certificate::DigitalCertificate;
pub use claims::{CommercialReceiptBuilder, DteClaimService};
pub use config::DteConfig;
pub use contracts::{
    Certifiable, CertificateResolver, ExchangeDirectory, Issuable, IssuerResolver, Itemable,
    MailboxDriver, MimeMessageParser, PdfRenderer, Receivable, SenderResolver, TenantResolver,
    TokenProvider,
};
pub use contracts::{DocumentStore, NewDocument};
pub use data::{
    ActivityCode, CessionData, CompanyData, GlobalModifierData, IecvTrackStatus, InboundEmailData,
    IssuerData, Item, MimeMessage, MimePart, PaymentTermData, PdfData, RcvRecord, ReceiverData,
    ReferenceData, ReferenceDocumentType, Taxes, Token, TrackStatus, TransportData,
};
pub use enums::{
    AecStatus, DteEnvironment, DteStatus, DteType, EnvelopeStatus, IecvProperty, IecvStatus,
    IecvType, InboundDteStatus, ModifierTarget, RcvType, ReclamoAction, ReferenceType,
    SiiAuthState, SiiRut, SiiTaxes, TokenType,
};
pub use envelopes::{
    ProcessOptions, assemble, assemble_for_sharing, pack_manual, pack_ready, process_envelope,
    reclaim_stale,
};
pub use error::DteError;
pub use iecv::{IecvBook, IecvPurchaseData};
pub use inbound::{DteAuthenticityVerifier, process_inbound};
pub use jobs::{
    CompileDte, PollDte, PollEnvelope, PollIecvTrackIdJob, ProcessEnvelope, SendInterchangeEnvelope,
};
pub use laracrust_rut::Rut;
pub use lifecycle::compile;
pub use mail::{InterchangeEnvelopeMail, RespuestaDteMail};
pub use mailbox::{RutEmailResolver, XmlExtractor};
#[cfg(feature = "pdf")]
pub use pdf::FulgurRenderer;
pub use pdf::PdfBuilder;
pub use provider::DteServiceProvider;
pub use rcv::{RcvReport, sync_rcv};

/// Compiles every Rust example of the README, so CI catches one that drifts from the code.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

/// Moves a large future to the heap, so callers do not carry it on their stack: without this a
/// debug build needs most of the 2 MiB a tokio worker gets. See `tests/stack.rs`.
pub(crate) fn boxed<T>(
    future: impl Future<Output = laravel::Result<T>>,
) -> Pin<Box<impl Future<Output = laravel::Result<T>>>> {
    Box::pin(future)
}
