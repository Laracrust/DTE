//! The `LibroCompraVenta` XML, element by element.

use laracrust_rut::Rut;
use laravel::time::civil::Date;

use crate::data::Taxes;
use crate::enums::IecvType;
use crate::models::SiiDte;
use crate::xml::XmlWriter;

/// One document of a purchases book, as the supplier issued it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IecvPurchaseData {
    /// SII code of the document.
    pub document_type: u32,
    /// Folio of the document.
    pub folio: u64,
    /// Issue date.
    pub issued_on: Date,
    /// Supplier.
    pub issuer_rut: Rut,
    /// Taxable pesos.
    pub amount_net: i64,
    /// Exempt pesos.
    pub amount_exempt: i64,
    /// Whether the IVA is of common use.
    pub iva_common_use: bool,
    /// Whether the document had no cost.
    pub no_cost: bool,
    /// Whether the whole IVA was retained.
    pub iva_retained_total: bool,
    /// SII code of the document it refers to.
    pub reference_type: Option<u32>,
    /// Folio of the document it refers to.
    pub reference_folio: Option<u64>,
}

impl IecvPurchaseData {
    /// A document without amounts; set the rest through the fields.
    #[must_use]
    pub fn new(document_type: u32, folio: u64, issued_on: Date, issuer_rut: Rut) -> Self {
        Self {
            document_type,
            folio,
            issued_on,
            issuer_rut,
            amount_net: 0,
            amount_exempt: 0,
            iva_common_use: false,
            no_cost: false,
            iva_retained_total: false,
            reference_type: None,
            reference_folio: None,
        }
    }

    /// The IVA on the net amount and the total it leaves, which drops a retained IVA.
    fn amounts(&self, iva: f64) -> (i64, i64) {
        let taxes = (self.amount_net as f64 * iva).round() as i64;
        let retained = if self.iva_retained_total { taxes } else { 0 };

        (
            taxes,
            self.amount_net + self.amount_exempt + taxes - retained,
        )
    }
}

/// A sales document with the rates of its additional taxes, which the ledger does not store.
pub(super) struct SalesLine<'a> {
    /// The document.
    pub dte: &'a SiiDte,
    /// Folio of the document.
    pub folio: u32,
    /// Issue date.
    pub issued_on: Date,
    /// Code, amount and rate in percent of each additional tax.
    pub taxes: Vec<(u32, i64, f64)>,
}

/// What the cover of a book states.
pub(super) struct Cover<'a> {
    /// Company of the book.
    pub issuer: &'a Rut,
    /// Who sends it.
    pub sender: &'a Rut,
    /// Month, `YYYY-MM`.
    pub period: &'a str,
    /// Date of the SII resolution.
    pub resolution_date: Date,
    /// Number of the SII resolution.
    pub resolution_number: u32,
}

/// The totals of one kind of document.
#[derive(Default)]
struct Totals {
    kind: u32,
    count: u32,
    exempt: i64,
    net: i64,
    iva: i64,
    common_count: u32,
    common_iva: i64,
    other: Taxes,
    total: i64,
}

/// Returns the totals of `kind`, adding them after the ones of the kinds seen before.
fn group(groups: &mut Vec<Totals>, kind: u32) -> &mut Totals {
    let at = groups
        .iter()
        .position(|totals| totals.kind == kind)
        .unwrap_or_else(|| {
            groups.push(Totals {
                kind,
                ..Totals::default()
            });
            groups.len() - 1
        });

    &mut groups[at]
}

/// Writes the sales book, unsigned.
pub(super) fn sales(
    cover: &Cover<'_>,
    lines: &[SalesLine<'_>],
    iva_rate: u32,
    factor: Option<f64>,
    moment: &str,
) -> String {
    let mut groups = Vec::new();

    for line in lines {
        let dte = line.dte;
        let totals = group(&mut groups, u32::from(dte.document_type));

        totals.count += 1;
        totals.exempt += dte.amount_exempt;
        totals.net += dte.amount_net;
        totals.total += dte.amount_total;

        if dte.iva_common_use {
            totals.common_count += 1;
            totals.common_iva += dte.amount_taxes;
        } else {
            totals.iva += dte.amount_taxes;
        }

        for &(code, amount, _) in &line.taxes {
            let previous = totals.other.iter().find(|&(known, _)| known == code);
            totals
                .other
                .put(code, previous.map_or(0, |(_, sum)| sum) + amount);
        }
    }

    let mut writer = start(cover, IecvType::Sales);
    summary(&mut writer, &groups, factor);

    for line in lines {
        let dte = line.dte;
        let rate = if dte.amount_taxes > 0 {
            format!("{:.2}", f64::from(iva_rate))
        } else {
            "0.00".to_owned()
        };

        writer
            .start("Detalle")
            .element("TpoDoc", &dte.document_type.to_string())
            .element("NroDoc", &line.folio.to_string())
            .element("TasaImp", &rate)
            .element("FchDoc", &line.issued_on.to_string())
            .element("RUTDoc", &dte.receiver.format_basic());
        amounts(&mut writer, dte.amount_exempt, dte.amount_net);

        if !dte.iva_common_use {
            writer.element("MntIVA", &dte.amount_taxes.to_string());
        } else if dte.amount_taxes > 0 {
            writer.element("IVAUsoComun", &dte.amount_taxes.to_string());
        }

        // PHP writes no `TasaImp` here, which the schema requires.
        for &(code, amount, rate) in &line.taxes {
            writer
                .start("OtrosImp")
                .element("CodImp", &code.to_string())
                .element("TasaImp", &format!("{rate:.2}"))
                .element("MntImp", &amount.to_string())
                .end();
        }

        writer
            .element("MntTotal", &dte.amount_total.to_string())
            .end();
    }

    finish(writer, moment)
}

/// Writes the purchases book, unsigned.
pub(super) fn purchases(
    cover: &Cover<'_>,
    entries: &[IecvPurchaseData],
    iva_rate: u32,
    factor: Option<f64>,
    moment: &str,
) -> String {
    let iva = f64::from(iva_rate) / 100.0;
    let mut groups = Vec::new();

    for entry in entries {
        let (taxes, total) = entry.amounts(iva);
        let totals = group(&mut groups, entry.document_type);

        totals.count += 1;
        totals.exempt += entry.amount_exempt;
        totals.net += entry.amount_net;
        // Unlike the sales book, the IVA of common use counts here too.
        totals.iva += taxes;
        totals.total += total;

        // Only common-use entries count here; PHP counted every entry of a mixed group.
        if entry.iva_common_use {
            totals.common_count += 1;
            totals.common_iva += taxes;
        }
    }

    let mut writer = start(cover, IecvType::Purchases);
    summary(&mut writer, &groups, factor);

    for entry in entries {
        let (taxes, total) = entry.amounts(iva);
        let rate = if entry.amount_net > 0 {
            format!("{:.2}", f64::from(iva_rate))
        } else {
            "0.00".to_owned()
        };

        writer
            .start("Detalle")
            .element("TpoDoc", &entry.document_type.to_string())
            .element("NroDoc", &entry.folio.to_string())
            .element("TasaImp", &rate);

        if entry.no_cost {
            writer.element("IndSinCosto", "1");
        }

        writer
            .element("FchDoc", &entry.issued_on.to_string())
            .element("RUTDoc", &entry.issuer_rut.format_basic());

        if let Some(kind) = entry.reference_type {
            writer.element("TpoDocRef", &kind.to_string());
        }
        // PHP writes `FolioRef`, which the schema does not have.
        if let Some(folio) = entry.reference_folio {
            writer.element("FolioDocRef", &folio.to_string());
        }

        amounts(&mut writer, entry.amount_exempt, entry.amount_net);

        let element = if entry.iva_common_use && taxes > 0 {
            "IVAUsoComun"
        } else {
            "MntIVA"
        };
        writer.element(element, &taxes.to_string());

        if entry.iva_retained_total {
            writer.element("IVARetTotal", &taxes.to_string());
        }

        writer.element("MntTotal", &total.to_string()).end();
    }

    finish(writer, moment)
}

/// Opens the book and writes its cover.
fn start(cover: &Cover<'_>, kind: IecvType) -> XmlWriter {
    let id = format!("Libro{}_{}", kind.value(), cover.period.replace('-', ""));
    let notification = match kind {
        IecvType::Sales => "1",
        IecvType::Purchases => "2",
    };
    let mut writer = XmlWriter::new();

    writer
        .declaration()
        .start("LibroCompraVenta")
        .attribute("xmlns", "http://www.sii.cl/SiiDte")
        .attribute("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
        .attribute(
            "xsi:schemaLocation",
            "http://www.sii.cl/SiiDte LibroCV_v10.xsd",
        )
        .attribute("version", "1.0")
        .start("EnvioLibro")
        .attribute("ID", &id)
        .start("Caratula")
        .element("RutEmisorLibro", &cover.issuer.format_basic())
        .element("RutEnvia", &cover.sender.format_basic())
        .element("PeriodoTributario", cover.period)
        .element("FchResol", &cover.resolution_date.to_string())
        .element("NroResol", &cover.resolution_number.to_string())
        .element("TipoOperacion", kind.value())
        .element("TipoLibro", "ESPECIAL")
        .element("TipoEnvio", "TOTAL")
        .element("FolioNotificacion", notification)
        .end();

    writer
}

/// Writes the totals per kind of document.
fn summary(writer: &mut XmlWriter, groups: &[Totals], factor: Option<f64>) {
    writer.start("ResumenPeriodo");

    for totals in groups {
        writer
            .start("TotalesPeriodo")
            .element("TpoDoc", &totals.kind.to_string())
            .element("TotDoc", &totals.count.to_string())
            .element("TotMntExe", &totals.exempt.to_string())
            .element("TotMntNeto", &totals.net.to_string())
            .element("TotMntIVA", &totals.iva.to_string());

        if totals.common_count > 0 {
            writer
                .element("TotOpIVAUsoComun", &totals.common_count.to_string())
                .element("TotIVAUsoComun", &totals.common_iva.to_string());

            if let Some(factor) = factor {
                let credit = (totals.common_iva as f64 * factor).round() as i64;

                writer
                    .element("FctProp", &((factor * 1000.0).round() / 1000.0).to_string())
                    .element("TotCredIVAUsoComun", &credit.to_string());
            }
        }

        for (code, amount) in totals.other.iter() {
            writer
                .start("TotOtrosImp")
                .element("CodImp", &code.to_string())
                .element("TotMntImp", &amount.to_string())
                .end();
        }

        writer
            .element("TotMntTotal", &totals.total.to_string())
            .end();
    }

    writer.end();
}

/// Writes the exempt and taxable amounts of a line, leaving out the empty ones.
fn amounts(writer: &mut XmlWriter, exempt: i64, net: i64) {
    if exempt > 0 {
        writer.element("MntExe", &exempt.to_string());
    }
    if net > 0 {
        writer.element("MntNeto", &net.to_string());
    }
}

/// Stamps the moment of signature and closes the book.
fn finish(mut writer: XmlWriter, moment: &str) -> String {
    writer.element("TmstFirma", moment);
    writer.finish()
}
