//! Document types of SII.

code_enum! {
    /// The kind of a tax document, by SII code.
    #[derive(Default)]
    DteType {
        /// Paper invoice.
        InvoicePhysical = 30,
        /// Exempt paper invoice.
        InvoicePhysicalExempt = 32,
        /// Electronic invoice.
        #[default]
        Invoice = 33,
        /// Exempt electronic invoice.
        InvoiceExempt = 34,
        /// Receipt.
        Receipt = 39,
        /// Exempt receipt.
        ExemptReceipt = 41,
        /// Invoice liquidation.
        InvoiceLiquidation = 43,
        /// Purchase invoice.
        PurchaseInvoice = 46,
        /// Dispatch guide.
        DispatchGuide = 52,
        /// Debit note.
        DebitNote = 56,
        /// Credit note.
        CreditNote = 61,
    }
}

impl DteType {
    /// Types that an electronic cession (AEC) can transfer.
    pub const AEC_TRANSFERABLE: [Self; 4] = [
        Self::Invoice,
        Self::InvoiceExempt,
        Self::InvoiceLiquidation,
        Self::PurchaseInvoice,
    ];

    /// Types the receiver can accept or claim at SII.
    pub const CLAIMABLE: [Self; 3] = [Self::Invoice, Self::InvoiceExempt, Self::InvoiceLiquidation];

    /// Returns whether credit and debit notes can amend it.
    #[must_use]
    pub const fn is_amendable(self) -> bool {
        matches!(
            self,
            Self::Invoice | Self::InvoiceExempt | Self::InvoiceLiquidation
        )
    }

    /// The negation of [`is_amendable`](Self::is_amendable).
    #[must_use]
    pub const fn is_not_amendable(self) -> bool {
        !self.is_amendable()
    }

    /// Returns whether it is one of [`CLAIMABLE`](Self::CLAIMABLE).
    #[must_use]
    pub const fn is_claimable(self) -> bool {
        matches!(
            self,
            Self::Invoice | Self::InvoiceExempt | Self::InvoiceLiquidation
        )
    }

    /// The negation of [`is_claimable`](Self::is_claimable).
    #[must_use]
    pub const fn is_not_claimable(self) -> bool {
        !self.is_claimable()
    }

    /// Returns whether it is a receipt (boleta).
    #[must_use]
    pub const fn is_receipt(self) -> bool {
        matches!(self, Self::Receipt | Self::ExemptReceipt)
    }

    /// Returns whether the package can build it; PHP `builderClass()`.
    #[must_use]
    pub const fn has_builder(self) -> bool {
        matches!(
            self,
            Self::Invoice
                | Self::Receipt
                | Self::CreditNote
                | Self::DebitNote
                | Self::DispatchGuide
                | Self::PurchaseInvoice
                | Self::InvoiceLiquidation
        )
    }

    /// Returns the Spanish name of the type.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::InvoicePhysical => "Factura",
            Self::InvoicePhysicalExempt => "Factura Exenta",
            Self::Invoice => "Factura Electr\u{f3}nica",
            Self::InvoiceExempt => "Factura Electr\u{f3}nica Exenta",
            Self::Receipt => "Boleta",
            Self::ExemptReceipt => "Boleta Exenta",
            Self::InvoiceLiquidation => "Liquidaci\u{f3}n de Factura",
            Self::PurchaseInvoice => "Factura de Compra",
            Self::DispatchGuide => "Gu\u{ed}a de Despacho",
            Self::DebitNote => "Nota de D\u{e9}bito",
            Self::CreditNote => "Nota de Cr\u{e9}dito",
        }
    }

    /// Returns the SII schema of the type; physical documents have none.
    #[must_use]
    pub const fn schema_xsd(self) -> Option<&'static str> {
        match self {
            Self::InvoicePhysical | Self::InvoicePhysicalExempt => None,
            _ => Some("DTE_v10.xsd"),
        }
    }
}
