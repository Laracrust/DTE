//! Actions of the SII claim registry.

string_enum! {
    /// What the receiver declares about a document.
    ReclamoAction {
        /// Accepts the content of the document.
        Accept = "ACD",
        /// Rejects the content of the document.
        Reject = "RCD",
        /// Claims that no goods or service arrived.
        RejectGoods = "ERM",
        /// Claims a partial delivery.
        RejectPartial = "RFP",
        /// Acknowledges the goods or service.
        GoodsReceipt = "RMA",
    }
}
