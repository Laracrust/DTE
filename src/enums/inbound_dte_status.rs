//! Lifecycle of a received document.

string_enum! {
    /// What the company has done with a received document.
    #[derive(Default)]
    InboundDteStatus {
        /// Stored as `received`.
        #[default]
        Received = "received",
        /// Stored as `phantom_pending`.
        PhantomPending = "phantom_pending",
        /// Stored as `forged`.
        Forged = "forged",
        /// Stored as `technical_rejected`.
        TechnicalRejected = "technical_rejected",
        /// Stored as `technical_accepted`.
        TechnicalAccepted = "technical_accepted",
        /// Stored as `technical_discrepancy`.
        TechnicalDiscrepancy = "technical_discrepancy",
        /// Stored as `commercial_pending`.
        CommercialPending = "commercial_pending",
        /// Stored as `commercial_accepted`.
        CommercialAccepted = "commercial_accepted",
        /// Stored as `commercial_rejected`.
        CommercialRejected = "commercial_rejected",
        /// Stored as `goods_receipt`.
        GoodsReceipt = "goods_receipt",
    }
}

impl InboundDteStatus {
    /// Returns whether no further change can happen.
    #[must_use]
    pub const fn is_terminal_state(self) -> bool {
        matches!(
            self,
            Self::Forged
                | Self::TechnicalRejected
                | Self::CommercialAccepted
                | Self::CommercialRejected
        )
    }
}
