//! Events the package dispatches, the counterparts of the PHP `Events` classes.
//!
//! Inside a transaction, listeners run only after it commits.

use std::any::Any;
use std::sync::Arc;

use laracrust_rut::Rut;
use laravel::event::Event;

use crate::contracts::NewDocument;
use crate::data::RcvRecord;
use crate::enums::DteType;
use crate::models::{SiiAecCession, SiiCaf, SiiDte, SiiDteEnvelope, SiiIecv, SiiInboundDocument};

/// Declares events whose only data is one value.
macro_rules! events {
    ($($(#[$doc:meta])* $name:ident { $field:ident: $type:ty },)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Event)]
            pub struct $name {
                /// What the event is about.
                pub $field: $type,
            }
        )+
    };
}

events! {
    /// A cession was stored.
    AecCessionCreated { cession: SiiAecCession },
    /// A cession of this invoice is about to be built.
    AecCessionCreating { dte: SiiDte },
    /// A CAF was loaded.
    CafLoaded { caf: SiiCaf },
    /// SII accepted a document.
    DteAccepted { dte: SiiDte },
    /// The payload of a document is about to be built.
    DteBuilding { dte: SiiDte },
    /// The payload of a document was built.
    DteBuilt { dte: SiiDte },
    /// A document was compiled and signed.
    DteCompiled { dte: SiiDte },
    /// A document is about to be compiled.
    DteCompiling { dte: SiiDte },
    /// A document was stored.
    DteCreated { dte: SiiDte },
    /// A validated document is about to be stored.
    DteCreating { document: NewDocument },
    /// A failed document went back to draft.
    DteFailed { dte: SiiDte },
    /// SII rejected a document.
    DteRejected { dte: SiiDte },
    /// SII has a document we don't.
    DteUnregistered { record: RcvRecord },
    /// SII accepted an envelope.
    EnvelopeAccepted { envelope: SiiDteEnvelope },
    /// SII rejected an envelope.
    EnvelopeRejected { envelope: SiiDteEnvelope },
    /// An envelope is about to be uploaded.
    EnvelopeSending { envelope: SiiDteEnvelope },
    /// An envelope was uploaded.
    EnvelopeSent { envelope: SiiDteEnvelope },
    /// SII accepted a book.
    IecvAccepted { book: SiiIecv },
    /// SII rejected a book.
    IecvRejected { book: SiiIecv },
    /// A book was uploaded.
    IecvSent { book: SiiIecv },
    /// A received document was answered.
    InboundDteAnswered { document: SiiInboundDocument },
}

/// A CAF has no folios left.
#[derive(Debug, Clone, Event)]
pub struct CafDepleted {
    /// Company that ran out.
    pub issuer: Rut,
    /// Kind of document.
    pub document_type: DteType,
}

/// A CAF is close to its expiry date.
#[derive(Debug, Clone, Event)]
pub struct CafExpiring {
    /// The CAF.
    pub caf: SiiCaf,
    /// Days until it expires.
    pub days_left: i64,
}

/// Folios of a CAF were annulled.
#[derive(Debug, Clone, Event)]
pub struct CafFoliosAnnuled {
    /// The CAF.
    pub caf: SiiCaf,
    /// Folios annulled.
    pub folios: Vec<u32>,
}

/// Annulled folios were restored.
#[derive(Debug, Clone, Event)]
pub struct CafFoliosRestored {
    /// The CAF.
    pub caf: SiiCaf,
    /// Folios restored.
    pub folios: Vec<u32>,
}

/// A CAF is running out of folios.
#[derive(Debug, Clone, Event)]
pub struct CafNearDepleted {
    /// The CAF.
    pub caf: SiiCaf,
    /// Folios left.
    pub remaining_folios: u32,
    /// Share of the range left, in percent.
    pub percentage_remaining: f64,
}

/// A document tracked by the package, issued or received.
#[derive(Debug, Clone)]
pub enum TrackedDocument {
    /// One we issued.
    Issued(Box<SiiDte>),
    /// One we received.
    Received(Box<SiiInboundDocument>),
}

/// SII's register shows other data for a document.
#[derive(Debug, Clone, Event)]
pub struct DteAltered {
    /// Our copy.
    pub model: TrackedDocument,
    /// What SII has.
    pub record: RcvRecord,
}

/// A document of ours is unknown to SII.
#[derive(Debug, Clone, Event)]
pub struct DteOrphaned {
    /// The document.
    pub model: TrackedDocument,
}

/// A received document was acknowledged with a signed receipt.
#[derive(Debug, Clone, Event)]
pub struct InboundDteAcknowledged {
    /// The document.
    pub document: SiiInboundDocument,
    /// The receipt.
    pub receipt_xml: String,
}

/// A document arrived.
#[derive(Debug, Clone, Event)]
pub struct InboundDteReceived {
    /// The document.
    pub document: SiiInboundDocument,
    /// Tenant the resolver found.
    pub tenant: Arc<dyn Any + Send + Sync>,
}

/// A document with a false signature arrived.
#[derive(Debug, Clone, Event)]
pub struct InboundForgedDteReceived {
    /// The document.
    pub document: SiiInboundDocument,
    /// Tenant the resolver found.
    pub tenant: Arc<dyn Any + Send + Sync>,
}
