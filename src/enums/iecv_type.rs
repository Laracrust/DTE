//! Which book of the IECV.

string_enum! {
    /// Sales or purchases book, as SII names it.
    IecvType {
        /// Stored as `VENTA`.
        Sales = "VENTA",
        /// Stored as `COMPRA`.
        Purchases = "COMPRA",
    }
}
