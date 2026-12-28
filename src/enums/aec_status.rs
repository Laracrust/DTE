//! Lifecycle of an electronic cession.

string_enum! {
    /// Where a cession is on its way to SII.
    #[derive(Default)]
    AecStatus {
        /// Stored as `pending`.
        #[default]
        Pending = "pending",
        /// Stored as `signing`.
        Signing = "signing",
        /// Stored as `uploaded`.
        Uploaded = "uploaded",
        /// Stored as `accepted`.
        Accepted = "accepted",
        /// Stored as `rejected`.
        Rejected = "rejected",
    }
}

impl AecStatus {
    /// Returns whether no further change can happen.
    #[must_use]
    pub const fn is_terminal_state(self) -> bool {
        matches!(self, Self::Accepted | Self::Rejected)
    }
}
