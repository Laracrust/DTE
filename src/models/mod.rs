//! Database models of documents, folios, envelopes and their history.

#[macro_use]
mod shared;

mod aec_cession;
mod caf;
mod dte_payload;
mod envelope;
mod envelope_payload;
mod iecv;
mod inbound_document;
mod inbound_payload;
mod interchange_log;
mod reference;
mod sii_dte;
mod totals;

pub use aec_cession::{SiiAecCession, SiiAecCessionFactory};
pub use caf::{CafXml, SiiCaf, SiiCafFactory};
pub use dte_payload::{SiiDtePayload, SiiDtePayloadFactory};
pub use envelope::{SiiDteEnvelope, SiiDteEnvelopeFactory};
pub use envelope_payload::{SiiDteEnvelopePayload, SiiDteEnvelopePayloadFactory};
pub use iecv::{SiiIecv, SiiIecvFactory};
pub use inbound_document::{SiiInboundDocument, SiiInboundDocumentFactory};
pub use inbound_payload::{SiiInboundDocumentPayload, SiiInboundDocumentPayloadFactory};
pub use interchange_log::{SiiInterchangeLog, SiiInterchangeLogFactory};
pub use reference::SiiDteReference;
pub use sii_dte::{DteFailure, SiiDte, SiiDteFactory};
pub use totals::TotalsCalculator;
