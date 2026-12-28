//! Typed payload blocks stored with each document, and the XML they write.
//!
//! The JSON of every block equals what the PHP package stores, so its database can be read.

mod blocks;
mod xml;

pub use blocks::{
    Block, Commission, DtePayment, GeoRef, HeaderIdDoc, HeaderTotals, Items, OtherCurrency,
    PayloadBlocks, PaymentBlock, Subtotal, TimberHandling, WithheldTax,
};
pub use xml::XmlSink;
