use crate::data::{IssuerData, Item, ReceiverData};

/// A value of the application that documents can be issued to, such as a customer model.
pub trait Receivable {
    /// Returns the receiver data.
    fn to_receiver(&self) -> ReceiverData;
}

/// A value of the application that issues documents, such as a company model.
pub trait Issuable {
    /// Returns the issuer data.
    fn to_issuer(&self) -> IssuerData;
}

/// A value of the application that can be a line of a document, such as a product model.
pub trait Itemable {
    /// Returns the line.
    fn to_item(&self) -> Item;
}
