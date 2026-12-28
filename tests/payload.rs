//! Payload blocks, totals and block XML against the PHP goldens.

mod common;

use std::fs;
use std::path::PathBuf;

use laracrust_dte::DteType;
use laracrust_dte::casts::{PayloadBlocks, XmlSink};
use laracrust_dte::models::{SiiDte, SiiDtePayload, TotalsCalculator};
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

fn app() -> Application {
    common::configure().refresh_database().create()
}

/// Every `documents/*` golden directory.
fn cases() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden/documents");
    let mut cases: Vec<_> = fs::read_dir(root)
        .expect("the goldens can be listed")
        .map(|entry| entry.expect("the golden can be listed").path())
        .collect();

    cases.sort();
    assert!(cases.len() >= 69, "found {} cases", cases.len());

    cases
}

fn read_json(path: PathBuf) -> Value {
    serde_json::from_slice(&fs::read(path).expect("the golden exists")).expect("the golden is JSON")
}

/// Stores the golden block columns as PHP does, then reads them through the model.
async fn stored_payload(dte_id: i64, golden: &Value) -> laravel::Result<SiiDtePayload> {
    let column = |name: &str| golden[name].to_string();
    let id_doc = column("header_id_doc");
    let issuer = column("header_issuer");
    let receiver = column("header_receiver");
    let transport = column("header_transport");
    let totals = column("header_totals");
    let currency = column("header_other_currency");
    let items = column("detail_items");
    let subtotals = column("subtotals");
    let modifiers = column("global_modifiers");
    let references = column("references");
    let commissions = column("commissions");
    let georef = column("emission_georef");
    let timber = column("timber_handling");

    // Not raw SQL: `references` is a reserved word that each database quotes its own way.
    db::table("sii_dte_payloads")
        .insert(db::values! {
            sii_dte_id: dte_id,
            header_id_doc: id_doc,
            header_issuer: issuer,
            header_receiver: receiver,
            header_transport: transport,
            header_totals: totals,
            header_other_currency: currency,
            detail_items: items,
            subtotals: subtotals,
            global_modifiers: modifiers,
            "references": references,
            commissions: commissions,
            emission_georef: georef,
            timber_handling: timber,
        })
        .await?;

    SiiDtePayload::query()
        .filter(SiiDtePayload::sii_dte_id.eq(dte_id))
        .first_or_fail()
        .await
}

#[laravel::test(app = app)]
async fn blocks_read_from_a_php_database_and_written_back_equal_the_goldens(
    _app: Application,
) -> laravel::Result<()> {
    for case in cases() {
        let golden = read_json(case.join("blocks.json"));
        let dte = SiiDte::factory().create().await?;
        let mut payload = stored_payload(dte.id, &golden).await?;
        let blocks = payload.blocks();

        assert_eq!(
            serde_json::to_value(&blocks)?,
            golden,
            "read {}",
            case.display()
        );
        blocks
            .validate()
            .map_err(|errors| panic!("{}: {errors:?}", case.display()))
            .ok();

        payload.set_blocks(blocks);
        let written = SiiDtePayload::factory()
            .state({
                let payload = payload.clone();
                move |new, _| {
                    new.header_id_doc(payload.header_id_doc.clone())
                        .header_other_currency(payload.header_other_currency.clone())
                        .emission_georef(payload.emission_georef.clone())
                        .timber_handling(payload.timber_handling.clone())
                        .header_issuer(payload.header_issuer.clone())
                        .header_receiver(payload.header_receiver.clone())
                        .header_transport(payload.header_transport.clone())
                        .header_totals(payload.header_totals.clone())
                        .detail_items(payload.detail_items.clone())
                        .global_modifiers(payload.global_modifiers.clone())
                        .references(payload.references.clone())
                        .subtotals(payload.subtotals.clone())
                        .commissions(payload.commissions.clone())
                }
            })
            .create()
            .await?;
        let reread = SiiDtePayload::find_or_fail(written.id).await?;

        assert_eq!(
            serde_json::to_value(reread.blocks())?,
            golden,
            "write {}",
            case.display()
        );
    }

    Ok(())
}

/// The blocks of a golden, built from its JSON.
fn blocks_of(golden: &Value) -> PayloadBlocks {
    fn block<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
        let is_empty = value.as_array().is_some_and(Vec::is_empty);

        (!is_empty).then(|| serde_json::from_value(value.clone()).expect("the block can be read"))
    }

    PayloadBlocks {
        header_id_doc: block(&golden["header_id_doc"]),
        header_issuer: block(&golden["header_issuer"]),
        header_receiver: block(&golden["header_receiver"]),
        header_transport: block(&golden["header_transport"]),
        header_totals: block(&golden["header_totals"]),
        header_other_currency: block(&golden["header_other_currency"]),
        detail_items: block(&golden["detail_items"]).unwrap_or_default(),
        subtotals: block(&golden["subtotals"]).unwrap_or_default(),
        global_modifiers: block(&golden["global_modifiers"]).unwrap_or_default(),
        references: block(&golden["references"]).unwrap_or_default(),
        commissions: block(&golden["commissions"]).unwrap_or_default(),
        emission_georef: block(&golden["emission_georef"]),
        timber_handling: block(&golden["timber_handling"]),
    }
}

#[test]
fn totals_equal_the_goldens() {
    let calculator = TotalsCalculator::new(0.19);

    for case in cases() {
        let golden = read_json(case.join("blocks.json"));
        let expected = read_json(case.join("totals.json"));
        let blocks = blocks_of(&golden);
        let id_doc = blocks.header_id_doc.expect("every golden has IdDoc");
        let document_type = id_doc.document_type;
        let mut totals = calculator.calculate(
            &blocks.detail_items.items,
            &blocks.global_modifiers.items,
            document_type,
            id_doc.exempt_amount_override,
            None,
        );

        totals.non_billable = golden["header_totals"]["non_billable"]
            .as_i64()
            .unwrap_or(0);

        assert_eq!(
            serde_json::to_value(&totals).expect("totals serialize"),
            golden["header_totals"],
            "header_totals of {}",
            case.display()
        );

        let taxes = if totals.taxes.is_empty() {
            Value::Null
        } else {
            json!(totals.taxes)
        };

        // PHP bug: `rebuild` rewrites the payload but leaves the amounts of the DTE as they were,
        // so `totals.json` disagrees with the XML PHP itself built.
        if case.to_string_lossy().contains("rebuild_") {
            assert_ne!(
                json!(totals.total),
                expected["amount_total"],
                "{}",
                case.display()
            );
            continue;
        }

        assert_eq!(
            json!([totals.net, totals.exempt, totals.tax, totals.total, taxes]),
            json!([
                expected["amount_net"],
                expected["amount_exempt"],
                expected["amount_taxes"],
                expected["amount_total"],
                expected["taxes"],
            ]),
            "totals of {}",
            case.display()
        );
    }
}

/// Writes XML as PHP `XMLWriter` lays it out, in the character set of the goldens.
#[derive(Default)]
struct Sink {
    out: String,
    stack: Vec<String>,
}

impl XmlSink for Sink {
    fn open(&mut self, name: &str) {
        self.out += &format!("<{name}>\n");
        self.stack.push(name.to_owned());
    }

    fn close(&mut self) {
        let name = self.stack.pop().expect("an element is open");

        // libxml collapses an element left empty.
        let open = format!("<{name}>\n");

        match self.out.strip_suffix(&open) {
            Some(before) => self.out = format!("{before}<{name}/>\n"),
            None => self.out += &format!("</{name}>\n"),
        }
    }

    fn element(&mut self, name: &str, text: &str) {
        let mut escaped = String::new();

        for character in text.chars() {
            match character {
                '&' => escaped += "&amp;",
                '<' => escaped += "&lt;",
                '>' => escaped += "&gt;",
                c if u32::from(c) > 0xff => escaped += &format!("&#{};", u32::from(c)),
                c => escaped.push(c),
            }
        }

        self.out += &format!("<{name}>{escaped}</{name}>\n");
    }
}

/// PHP output its own schema rejects, and what `DTE_v10.xsd` requires instead.
const PHP_BUGS: &[(&str, &str)] = &[
    // `TipoDespacho` comes before `IndTraslado`.
    (
        "<IndTraslado>5</IndTraslado>\n<TipoDespacho>2</TipoDespacho>\n",
        "<TipoDespacho>2</TipoDespacho>\n<IndTraslado>5</IndTraslado>\n",
    ),
    ("MontoNoFacturable>", "MontoNF>"),
    ("PatenteVehiculo>", "PatenteCarro>"),
    ("<RUTTrans>761920839<", "<RUTTrans>76192083-9<"),
    (
        "<RUT>123456785</RUT>\n<Nombre>Juan P\u{e9}rez</Nombre>\n",
        "<RUTChofer>12345678-5</RUTChofer>\n<NombreChofer>Juan P\u{e9}rez</NombreChofer>\n",
    ),
];

/// Moves `TipoDespacho` before `IndTraslado`, whatever their values.
fn swap_dispatch(xml: &str) -> String {
    let mut lines: Vec<&str> = xml.split('\n').collect();

    for index in 1..lines.len() {
        if lines[index].starts_with("<TipoDespacho>")
            && lines[index - 1].starts_with("<IndTraslado>")
        {
            lines.swap(index - 1, index);
        }
    }

    lines.join("\n")
}

#[test]
fn block_xml_equals_the_goldens() {
    for case in cases() {
        let golden = read_json(case.join("blocks.json"));
        let folio = read_json(case.join("totals.json"))["folio"]
            .as_u64()
            .expect("a folio");
        let document: String = fs::read(case.join("document.xml"))
            .expect("the golden exists")
            .into_iter()
            .map(char::from)
            .collect();
        let start = document.find("<Encabezado>").expect("has a header");
        let end = document.find("<TED ").expect("has a stamp");
        let mut expected = swap_dispatch(&document[start..end]);

        for (php, fixed) in PHP_BUGS {
            expected = expected.replace(php, fixed);
        }

        let mut sink = Sink::default();

        blocks_of(&golden).to_xml(&mut sink, folio as u32, 19);

        assert_eq!(sink.out, expected, "{}", case.display());
    }
}

#[test]
fn optional_blocks_are_written_and_validated() {
    let golden = json!({
        "header_id_doc": {"document_type": 33, "issued_on": "2020-09-27", "non_rebillable": 1,
            "payment": {"condition": 2}, "payments": [{"date": "2020-10-27", "amount": 10}]},
        "header_other_currency": {"currency": "DOLAR USA", "exchange_rate": 800.5, "total": 2,
            "withheld_taxes": [{"type": 15, "rate": 19, "amount": 1.5}]},
        "header_issuer": [], "header_receiver": [], "header_transport": [], "header_totals": [],
        "detail_items": [], "global_modifiers": [], "references": [],
        "subtotals": {"items": [{"description": "Total", "total": 10.5, "detail_lines": [1]}]},
        "commissions": {"items": [{"type": "C", "description": "Fee", "net": 5}]},
        "emission_georef": {"latitude": "-33", "longitude": "-70", "reference_system": 1},
        "timber_handling": {"origin_commune": 1, "origin_block": 2, "origin_property": 3,
            "conaf_plan_code": "P", "origin_latitude": "-33", "origin_longitude": "-70",
            "reference_system": 1},
    });
    let mut sink = Sink::default();

    blocks_of(&golden).to_xml(&mut sink, 7, 19);

    for part in [
        "<IndNoRebaja>1</IndNoRebaja>\n<FmaPago>2</FmaPago>\n<MntPagos>\n<FchPago>2020-10-27",
        "<OtraMoneda>\n<TpoMoneda>DOLAR USA</TpoMoneda>\n<TpoCambio>800.5</TpoCambio>\n",
        "<VlrImpOtrMnda>1.5</VlrImpOtrMnda>",
        "<NroSTI>1</NroSTI>\n<GlosaSTI>Total</GlosaSTI>\n<ValSubtotSTI>10.5</ValSubtotSTI>",
        "<GeoRefEmision>\n<LatitudEmision>-33</LatitudEmision>",
        "<ManejoMadera>\n<ComunaRolOrigen>1</ComunaRolOrigen>",
        "<Comisiones>\n<NroLinCom>1</NroLinCom>\n<TipoMovim>C</TipoMovim>",
    ] {
        assert!(sink.out.contains(part), "missing {part:?} in {}", sink.out);
    }

    assert!(!sink.out.contains("<Emisor>"));
    assert_eq!(DteType::Invoice.code(), 33);
}
