//! Reference documents that are not DTE.

string_enum! {
    /// A referenced document that is not a DTE, by SII code.
    ReferenceType {
        /// Code of PurchaseOrder.
        PurchaseOrder = "801",
        /// Code of OrderNote.
        OrderNote = "802",
        /// Code of Contract.
        Contract = "803",
        /// Code of Resolution.
        Resolution = "804",
        /// Code of ChileCompraProcess.
        ChileCompraProcess = "805",
        /// Code of ChileCompraFile.
        ChileCompraFile = "806",
        /// Code of Dus.
        Dus = "807",
        /// Code of BillOfLading.
        BillOfLading = "808",
        /// Code of AirWaybill.
        AirWaybill = "809",
        /// Code of MicDta.
        MicDta = "810",
        /// Code of Waybill.
        Waybill = "811",
        /// Code of SnaResolution.
        SnaResolution = "812",
        /// Code of Passport.
        Passport = "813",
        /// Code of DepositCertificate.
        DepositCertificate = "814",
        /// Code of PledgeVoucher.
        PledgeVoucher = "815",
        /// Code of TestSet.
        TestSet = "SET",
        /// Code of ServiceEntrySheet.
        ServiceEntrySheet = "HES",
    }
}

impl ReferenceType {
    /// Returns the Spanish name of the reference.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PurchaseOrder => "Orden de Compra",
            Self::OrderNote => "Nota de Pedido",
            Self::Contract => "Contrato",
            Self::Resolution => "Resoluci\u{f3}n",
            Self::ChileCompraProcess => "Proceso ChileCompra",
            Self::ChileCompraFile => "Ficha ChileCompra",
            Self::Dus => "Documento \u{da}nico de Salida",
            Self::BillOfLading => "B/L (Conocimiento de Embarque)",
            Self::AirWaybill => "Gu\u{ed}a A\u{e9}rea",
            Self::MicDta => "Manifiesto Internacional de Carga",
            Self::Waybill => "Carta de Porte",
            Self::SnaResolution => {
                "Resoluci\u{f3}n del SNA donde califica Servicios de Exportaci\u{f3}n"
            }
            Self::Passport => "Pasaporte",
            Self::DepositCertificate => "Certificado de Dep\u{f3}sito Bolsa de Productos de Chile",
            Self::PledgeVoucher => "Vale de Prenda Bolsa de Productos de Chile",
            Self::TestSet => "Set de Pruebas",
            Self::ServiceEntrySheet => "Hoja de Entrada de Servicios",
        }
    }
}
