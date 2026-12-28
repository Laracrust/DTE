//! What each block writes. Element order follows `DTE_v10.xsd`, which wins where PHP differs.

use laracrust_rut::Rut;
use laravel::time::Timestamp;

use super::{
    Commission, GeoRef, HeaderIdDoc, HeaderTotals, Items, OtherCurrency, PayloadBlocks, Subtotal,
    TimberHandling,
};
use crate::data::{
    ActivityCode, GlobalModifierData, IssuerData, Item, ReceiverData, ReferenceData,
    ReferenceDocumentType, TransportData,
};

/// The XML writer the blocks write to. Escaping and encoding belong to the implementation.
pub trait XmlSink {
    /// Starts an element that holds other elements.
    fn open(&mut self, name: &str);

    /// Ends the element opened last.
    fn close(&mut self);

    /// Writes an element that holds only text.
    fn element(&mut self, name: &str, text: &str);
}

impl PayloadBlocks {
    /// Writes `Encabezado` and every block after it, in document order. The stamp and the signing
    /// time are left to the caller.
    pub fn to_xml(&self, xml: &mut dyn XmlSink, folio: u32, iva_rate: u32) {
        xml.open("Encabezado");

        if let Some(block) = &self.header_id_doc {
            block.to_xml(xml, Some(folio));
        }
        if let Some(issuer) = &self.header_issuer {
            issuer_to_xml(issuer, xml);
        }
        if let Some(receiver) = &self.header_receiver {
            receiver_to_xml(receiver, xml);
        }
        if let Some(transport) = &self.header_transport {
            transport_to_xml(transport, xml);
        }
        if let Some(totals) = &self.header_totals {
            totals.to_xml(xml, iva_rate);
        }
        if let Some(currency) = &self.header_other_currency {
            currency.to_xml(xml);
        }

        xml.close();

        self.detail_items.to_xml(xml);
        self.subtotals.to_xml(xml);
        self.global_modifiers.to_xml(xml);
        self.references.to_xml(xml);

        if let Some(georef) = &self.emission_georef {
            georef.to_xml(xml);
        }
        if let Some(timber) = &self.timber_handling {
            timber.to_xml(xml);
        }

        self.commissions.to_xml(xml);
    }
}

impl HeaderIdDoc {
    /// Writes `IdDoc`; `folio` is left out while the document has none.
    pub fn to_xml(&self, xml: &mut dyn XmlSink, folio: Option<u32>) {
        xml.open("IdDoc");
        xml.element("TipoDTE", &self.document_type.code().to_string());
        optional(xml, "Folio", folio);
        xml.element("FchEmis", &self.issued_on);
        optional(xml, "IndNoRebaja", self.non_rebillable);
        optional(xml, "TipoDespacho", self.tipo_despacho);
        optional(xml, "IndTraslado", self.ind_traslado);
        optional(xml, "IndMntNeto", self.ind_mnt_neto);

        if let Some(payment) = &self.payment {
            xml.element("FmaPago", &payment.condition);
        }

        for row in self.payments.iter().flatten() {
            xml.open("MntPagos");
            xml.element("FchPago", &row.date);
            xml.element("MntPago", &row.amount.to_string());
            optional(xml, "GlosaPagos", row.gloss.as_deref());
            xml.close();
        }

        if let Some(payment) = &self.payment {
            optional(xml, "FchVenc", payment.expiration_date.as_deref());
        }

        xml.close();
    }
}

/// Writes `Emisor`.
fn issuer_to_xml(issuer: &IssuerData, xml: &mut dyn XmlSink) {
    xml.open("Emisor");
    xml.element("RUTEmisor", &issuer.rut.format_basic());
    xml.element("RznSoc", &issuer.name);
    xml.element("GiroEmis", &issuer.activity);
    optional(xml, "Telefono", issuer.telephone.as_deref());

    let codes = match &issuer.activity_code {
        ActivityCode::One(code) => std::slice::from_ref(code),
        ActivityCode::Many(codes) => codes,
    };

    for code in codes {
        xml.element("Acteco", code);
    }

    optional(xml, "CdgSIISucur", issuer.branch.as_deref());
    optional(xml, "DirOrigen", Some(issuer.address.as_str()));
    optional(xml, "CmnaOrigen", Some(issuer.commune.as_str()));
    optional(xml, "CiudadOrigen", issuer.city.as_deref());
    xml.close();
}

/// Writes `Receptor`.
fn receiver_to_xml(receiver: &ReceiverData, xml: &mut dyn XmlSink) {
    xml.open("Receptor");
    xml.element("RUTRecep", &receiver.rut.format_basic());
    xml.element("RznSocRecep", &receiver.name);
    optional(xml, "GiroRecep", receiver.activity.as_deref());
    optional(xml, "CorreoRecep", receiver.email.as_deref());
    optional(xml, "DirRecep", receiver.address.as_deref());
    optional(xml, "CmnaRecep", receiver.commune.as_deref());
    optional(xml, "CiudadRecep", receiver.city.as_deref());
    xml.close();
}

/// Writes `Transporte`; with nothing known it stays empty, as PHP writes it.
fn transport_to_xml(transport: &TransportData, xml: &mut dyn XmlSink) {
    let basic = |rut: &Option<Rut>| rut.as_ref().map(Rut::format_basic);

    xml.open("Transporte");
    optional(xml, "Patente", transport.vehicle_plate.as_deref());
    optional(xml, "PatenteCarro", transport.trailer_plate.as_deref());
    optional(xml, "RUTTrans", basic(&transport.carrier_rut));

    if let Some(driver) = basic(&transport.driver_rut) {
        xml.open("Chofer");
        xml.element("RUTChofer", &driver);
        optional(xml, "NombreChofer", transport.driver_name.as_deref());
        xml.close();
    }

    optional(xml, "DirDest", transport.destination_address.as_deref());
    optional(xml, "CmnaDest", transport.destination_commune.as_deref());
    optional(xml, "CiudadDest", transport.destination_city.as_deref());
    xml.close();
}

impl HeaderTotals {
    /// Writes `Totales`, with `iva_rate` as `TasaIVA` when there is IVA.
    pub fn to_xml(&self, xml: &mut dyn XmlSink, iva_rate: u32) {
        xml.open("Totales");
        positive(xml, "MntNeto", self.net);
        positive(xml, "MntExe", self.exempt);

        if self.tax > 0 {
            xml.element("TasaIVA", &iva_rate.to_string());
            xml.element("IVA", &self.tax.to_string());
        }

        for (code, amount) in self.taxes.iter() {
            xml.open("ImptoReten");
            xml.element("TipoImp", &code.to_string());
            xml.element("MontoImp", &amount.to_string());
            xml.close();
        }

        xml.element("MntTotal", &self.total.to_string());
        positive(xml, "MontoNF", self.non_billable);
        xml.close();
    }
}

impl OtherCurrency {
    /// Writes `OtraMoneda`.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        xml.open("OtraMoneda");
        xml.element("TpoMoneda", &self.currency);
        optional(xml, "TpoCambio", self.exchange_rate.map(float));
        optional(xml, "MntNetoOtrMnda", self.net.map(float));
        optional(xml, "MntExeOtrMnda", self.exempt.map(float));
        optional(xml, "MntFaeCarneOtrMnda", self.livestock_base.map(float));
        optional(xml, "MntMargComOtrMnda", self.commercial_margin.map(float));
        optional(xml, "IVAOtrMnda", self.tax.map(float));

        for row in self.withheld_taxes.iter().flatten() {
            xml.open("ImpRetOtrMnda");
            xml.element("TipoImpOtrMnda", &row.kind.to_string());
            optional(xml, "TasaImpOtrMnda", row.rate.map(float));
            xml.element("VlrImpOtrMnda", &float(row.amount));
            xml.close();
        }

        optional(xml, "IVANoRetOtrMnda", self.unretained_tax.map(float));
        xml.element("MntTotOtrMnda", &float(self.total));
        xml.close();
    }
}

impl Items<Item> {
    /// Writes one `Detalle` per item.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        for (line, item) in self.items.iter().enumerate() {
            xml.open("Detalle");
            xml.element("NroLinDet", &(line + 1).to_string());

            if let Some(code) = item.code.as_deref().filter(|code| !code.trim().is_empty()) {
                xml.open("CdgItem");
                xml.element("TpoCodigo", item.code_type.as_deref().unwrap_or("INT1"));
                xml.element("VlrCodigo", code);
                xml.close();
            }

            if item.exempt {
                xml.element("IndExe", "1");
            }

            xml.element("NmbItem", &item.name);
            optional(xml, "DscItem", item.description.as_deref());

            // A zero quantity marks a tax-only line. SII rejects a literal zero, so it is
            // written as 1 and the unit price is left out.
            let quantity = if item.quantity <= 0.0 {
                1.0
            } else {
                item.quantity
            };

            xml.element("QtyItem", &decimal(quantity));
            optional(xml, "UnmdItem", item.unit.as_deref());

            let total = item.calculate_amount();

            if total > 0 && item.quantity > 0.0 {
                xml.element("PrcItem", &decimal(item.unit_price));
            }

            let discount = item.calculate_discount();

            if discount > 0.0 {
                if item.discount_percentage > 0.0 {
                    xml.element("DescuentoPct", &float(item.discount_percentage));
                }

                xml.element("DescuentoMonto", &float(discount.round()));
            }

            for (code, _) in item.taxes.iter() {
                xml.element("CodImpAdic", &code.to_string());
            }

            xml.element("MontoItem", &total.to_string());
            xml.close();
        }
    }
}

impl Items<Subtotal> {
    /// Writes one `SubTotInfo` per subtotal.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        for (line, row) in self.items.iter().enumerate() {
            xml.open("SubTotInfo");
            xml.element("NroSTI", &(line + 1).to_string());
            xml.element("GlosaSTI", &row.description);
            optional(xml, "OrdenSTI", row.order);
            optional(xml, "SubTotNetoSTI", row.net.map(float));
            optional(xml, "SubTotIVASTI", row.tax.map(float));
            optional(xml, "SubTotAdicSTI", row.additional_tax.map(float));
            optional(xml, "SubTotExeSTI", row.exempt.map(float));
            optional(xml, "ValSubtotSTI", row.total.map(float));

            for detail in row.detail_lines.iter().flatten() {
                xml.element("LineasDeta", &detail.to_string());
            }

            xml.close();
        }
    }
}

impl Items<GlobalModifierData> {
    /// Writes one `DscRcgGlobal` per global discount or surcharge.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        for (line, modifier) in self.items.iter().enumerate() {
            xml.open("DscRcgGlobal");
            xml.element("NroLinDR", &(line + 1).to_string());
            xml.element("TpoMov", &modifier.kind);

            if let Some(text) = modifier
                .description
                .as_deref()
                .filter(|t| !t.trim().is_empty())
            {
                // PHP cuts 45 bytes, which can split a character.
                xml.element("GlosaDR", &text.chars().take(45).collect::<String>());
            }

            xml.element("TpoValor", &modifier.value_type);
            xml.element(
                "ValorDR",
                &float((modifier.value * 10_000.0).round() / 10_000.0),
            );

            if modifier.target > 0 {
                xml.element("IndExeDR", &modifier.target.to_string());
            }

            xml.close();
        }
    }
}

impl Items<ReferenceData> {
    /// Writes one `Referencia` per reference; a missing date means today in Santiago.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        for (line, reference) in self.items.iter().enumerate() {
            let document_type = match reference.document_type {
                ReferenceDocumentType::Dte(dte) => dte.code().to_string(),
                ReferenceDocumentType::Other(other) => other.value().to_owned(),
            };
            let date = reference.date.map_or_else(today, |date| date.to_string());

            xml.open("Referencia");
            xml.element("NroLinRef", &(line + 1).to_string());
            xml.element("TpoDocRef", &document_type);
            optional(xml, "FolioRef", reference.folio.as_deref());
            xml.element("FchRef", &date);
            optional(xml, "CodRef", reference.reference_code);
            optional(xml, "RazonRef", reference.reason.as_deref());
            xml.close();
        }
    }
}

impl Items<Commission> {
    /// Writes one `Comisiones` per commission.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        for (line, commission) in self.items.iter().enumerate() {
            xml.open("Comisiones");
            xml.element("NroLinCom", &(line + 1).to_string());
            xml.element("TipoMovim", &commission.kind);
            xml.element("Glosa", &commission.description);
            optional(xml, "TasaComision", commission.rate.map(float));
            optional(xml, "ValComNeto", commission.net);
            optional(xml, "ValComExe", commission.exempt);
            optional(xml, "ValComIVA", commission.tax);
            xml.close();
        }
    }
}

impl GeoRef {
    /// Writes `GeoRefEmision`.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        xml.open("GeoRefEmision");
        xml.element("LatitudEmision", &self.latitude);
        xml.element("LongitudEmision", &self.longitude);
        xml.element("SistemaReferencia", &self.reference_system.to_string());
        xml.close();
    }
}

impl TimberHandling {
    /// Writes `ManejoMadera`.
    pub fn to_xml(&self, xml: &mut dyn XmlSink) {
        xml.open("ManejoMadera");
        xml.element("ComunaRolOrigen", &self.origin_commune.to_string());
        xml.element("MnzRolOrigen", &self.origin_block.to_string());
        xml.element("PrdRolOrigen", &self.origin_property.to_string());
        optional(xml, "ComunaRolDestino", self.destination_commune);
        optional(xml, "MnzRolDestino", self.destination_block);
        optional(xml, "PrdRolDestino", self.destination_property);
        xml.element("CodPlanConaf", &self.conaf_plan_code);
        optional(xml, "AvisoEjecucionFaena", self.logging_notice.as_deref());
        xml.element("LatitudOrigenMadera", &self.origin_latitude);
        xml.element("LongitudOrigenMadera", &self.origin_longitude);
        optional(
            xml,
            "LatitudDestinoMadera",
            self.destination_latitude.as_deref(),
        );
        optional(
            xml,
            "LongitudDestinoMadera",
            self.destination_longitude.as_deref(),
        );
        xml.element(
            "SistemareferenciaMadera",
            &self.reference_system.to_string(),
        );
        xml.close();
    }
}

/// Writes the element when there is a value and its text is not empty.
fn optional(xml: &mut dyn XmlSink, name: &str, value: Option<impl ToString>) {
    if let Some(text) = value
        .map(|value| value.to_string())
        .filter(|text| !text.is_empty())
    {
        xml.element(name, &text);
    }
}

/// Writes the element when the amount is above zero.
fn positive(xml: &mut dyn XmlSink, name: &str, amount: i64) {
    if amount > 0 {
        xml.element(name, &amount.to_string());
    }
}

/// Formats a number as PHP casts a float to text: 14 significant digits, no trailing zeros.
fn float(value: f64) -> String {
    format!("{value:.13e}")
        .parse::<f64>()
        .unwrap_or(value)
        .to_string()
}

/// Formats with up to six decimals, without trailing zeros.
fn decimal(value: f64) -> String {
    format!("{value:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

/// Today's date in Santiago as `YYYY-MM-DD`.
fn today() -> String {
    let now: Timestamp = laravel::now().timestamp();

    now.in_tz("America/Santiago")
        .map_or_else(|_| now.to_string(), |local| local.date().to_string())
}
