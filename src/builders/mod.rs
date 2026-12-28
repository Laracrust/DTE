//! Fluent builders of tax documents, one alias of [`DocumentBuilder`] per kind.
//!
//! Builder methods never fail: a wrong value is reported by
//! [`validate`](DocumentBuilder::validate), which `draft`, `build` and `send` call before anything
//! is written.
//!
//! ```no_run
//! use laracrust_dte::builders::InvoiceBuilder;
//! use laracrust_dte::{Item, ReceiverData, Rut};
//!
//! # async fn example() -> laravel::Result<()> {
//! let invoice = InvoiceBuilder::new()
//!     .received_by(
//!         ReceiverData::new(Rut::from_num(77_777_777), "Helados S.A.")
//!             .activity("Food")
//!             .address("Main 1")
//!             .commune("Santiago"),
//!     )
//!     .add_item(Item::new("Crema de Leche", 12_000))
//!     .build()
//!     .await?;
//! # Ok(())
//! # }
//! ```

mod document;
mod kinds;

pub use document::DocumentBuilder;
pub use kinds::{
    CorrectionTarget, CreditNote, CreditNoteBuilder, DebitNote, DebitNoteBuilder, DispatchGuide,
    DispatchGuideBuilder, DocumentKind, Invoice, InvoiceBuilder, InvoiceLiquidation,
    InvoiceLiquidationBuilder, NoteKind, PurchaseInvoice, PurchaseInvoiceBuilder, Receipt,
    ReceiptBuilder,
};
