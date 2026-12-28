//! Which SII service a token opens.

string_enum! {
    /// SOAP and REST tokens are not interchangeable.
    TokenType {
        /// Stored as `soap`.
        Soap = "soap",
        /// Stored as `rest`.
        Rest = "rest",
    }
}
