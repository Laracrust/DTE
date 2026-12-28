//! Which side of the RCV register.

string_enum! {
    /// Purchases or sales register.
    RcvType {
        /// Stored as `compras`.
        Purchases = "compras",
        /// Stored as `ventas`.
        Sales = "ventas",
    }
}
