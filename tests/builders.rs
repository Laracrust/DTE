//! Builder output against every PHP golden, and the rules that stop a document before a folio.

mod common;
#[path = "common/documents.rs"]
mod documents;

use std::fs;

use laracrust_dte::builders::{
    CreditNoteBuilder, DispatchGuideBuilder, InvoiceBuilder, PurchaseInvoiceBuilder, ReceiptBuilder,
};
use laracrust_dte::casts::{Commission, GeoRef, OtherCurrency, Subtotal, TimberHandling};
use laracrust_dte::encoding::{from_latin1, to_latin1};
use laracrust_dte::models::{SiiCaf, SiiDte, SiiDtePayload};
use laracrust_dte::xml::{XmlDocument, XsdValidator, sign_timbre, verify};
use laracrust_dte::{DteError, DteStatus, DteType, Item, ReceiverData, Rut, caf};
use laravel::Application;
use serde_json::Value;

/// Places where PHP writes something SII does not accept, and what Rust writes instead.
const PHP_BUGS: &[(&str, &str)] = &[
    ("MontoNoFacturable>", "MontoNF>"),
    ("PatenteVehiculo>", "PatenteCarro>"),
    ("<RUTTrans>761920839<", "<RUTTrans>76192083-9<"),
    (
        "<RUT>123456785</RUT>\n<Nombre>Juan P\u{e9}rez</Nombre>\n",
        "<RUTChofer>12345678-5</RUTChofer>\n<NombreChofer>Juan P\u{e9}rez</NombreChofer>\n",
    ),
    // `&` is dropped from the stamp by PHP's `createElement`.
    ("<RSR>Tom  \"Jerry\"", "<RSR>Tom &amp; \"Jerry\""),
    ("<IT1>A  B ", "<IT1>A &amp; B "),
];

/// A rebuilt document keeps the amounts of the first draft in PHP's stamp.
const STALE_STAMPS: &[(&str, &str, &str)] = &[
    ("rebuild_invoice", "<MNT>16748</MNT>", "<MNT>21270</MNT>"),
    (
        "rebuild_dispatch_guide",
        "<MNT>154688</MNT>",
        "<MNT>159448</MNT>",
    ),
];

/// Moves `TipoDespacho` before `IndTraslado`, as `DTE_v10.xsd` orders them.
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

/// Blanks the content of each element, which changes whenever the signed text does.
fn mask(xml: &str, elements: &[&str]) -> String {
    let mut xml = xml.to_owned();

    for element in elements {
        let close = format!("</{}>", element.split(' ').next().unwrap());
        let start = xml.find(&format!("<{element}>")).expect("the element") + element.len() + 2;
        let end = start + xml[start..].find(&close).expect("its end");

        xml.replace_range(start..end, "");
    }

    xml
}

/// Checks the stamp and the signature of a document PHP's golden cannot vouch for.
async fn check_signatures(xml: &str, dte: &SiiDte) -> laravel::Result<()> {
    let document = XmlDocument::parse(xml)?;
    let id = format!("F{}T{}", dte.folio.unwrap(), dte.document_type);

    verify(&document, Some(&id)).map_err(DteError::from)?;

    let caf = SiiCaf::find_or_fail(dte.sii_caf_id.unwrap()).await?;
    let key = caf::CafData::parse(&caf.xml.0)?.private_key;
    let details = document.find_by_name("DD")[0];
    let signature = document.text(document.find_by_name("FRMT")[0]);

    assert_eq!(sign_timbre(&document, details, &key)?, signature);

    Ok(())
}

/// The amounts `Totales` states, zero when absent.
fn xml_totals(xml: &str) -> [i64; 4] {
    let amount = |name: &str| {
        xml.split_once(&format!("<{name}>"))
            .and_then(|(_, rest)| rest.split_once('<'))
            .map_or(0, |(value, _)| value.parse().unwrap())
    };

    [
        amount("MntNeto"),
        amount("MntExe"),
        amount("IVA"),
        amount("MntTotal"),
    ]
}

/// MySQL's JSON columns hand object keys back sorted, so there the additional taxes of the lines
/// and of `Totales` are listed by code, as they would be to PHP. Other databases keep the golden's
/// order.
fn as_stored_by_the_database(xml: String) -> String {
    if !common::database_url().starts_with("mysql:") {
        return xml;
    }

    let xml = sort_runs(&xml, "<CodImpAdic>", "</CodImpAdic>\n");

    sort_runs(&xml, "<ImptoReten>", "</ImptoReten>\n")
}

/// Sorts every run of adjacent elements that start with `open` and end with `close`.
fn sort_runs(mut xml: &str, open: &str, close: &str) -> String {
    let mut sorted = String::new();

    while let Some(start) = xml.find(open) {
        sorted.push_str(&xml[..start]);
        xml = &xml[start..];
        let mut run = Vec::new();

        while xml.starts_with(open) {
            let end = xml.find(close).expect("a closed element") + close.len();
            run.push(&xml[..end]);
            xml = &xml[end..];
        }

        run.sort_unstable();
        sorted.extend(run);
    }

    sorted + xml
}

#[laravel::test(app = documents::app)]
async fn every_golden_document_is_built_byte_for_byte(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let names = documents::case_names();
    assert!(names.len() >= 69, "found {} cases", names.len());
    assert!((1..=8).all(|n| names.contains(&format!("ground_truth_dte_case_{n}"))));

    for name in &names {
        documents::reset().await?;
        let input = documents::read_json(name, "input.json");

        for previous in input["after"].as_array().into_iter().flatten() {
            documents::compile(&documents::read_json(
                previous.as_str().unwrap(),
                "input.json",
            ))
            .await?;
        }

        let dte = documents::compile(&input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let dte = SiiDte::find_or_fail(dte.id).await?;
        let xml = dte.xml_payload().await?;
        let golden = from_latin1(
            &fs::read(documents::case_dir(name).join("document.xml")).expect("the golden"),
        );
        let actual = from_latin1(&to_latin1(&xml));
        let mut expected = swap_dispatch(&golden);

        for (php, fixed) in PHP_BUGS {
            expected = expected.replace(php, fixed);
        }

        expected = as_stored_by_the_database(expected);

        // The stamp text differs from the golden, so its signature does too.
        let mut new_stamp = false;

        for (case, stale, fresh) in STALE_STAMPS {
            if name == case {
                assert!(expected.contains(stale), "{name}");
                expected = expected.replace(stale, fresh);
                new_stamp = true;
            }
        }
        new_stamp |= golden.contains("<RSR>Tom  ");

        assert_eq!(dte.status, DteStatus::Outbox, "{name}");

        let blocks = documents::blocks(&dte).await?;
        assert_eq!(blocks, documents::read_json(name, "blocks.json"), "{name}");

        let totals = documents::read_json(name, "totals.json");

        if input.get("rebuild").is_some() {
            // PHP leaves the columns stale after a rebuild; ours must equal the XML.
            assert_eq!(
                [
                    dte.amount_net,
                    dte.amount_exempt,
                    dte.amount_taxes,
                    dte.amount_total,
                ],
                xml_totals(&xml),
                "{name}"
            );
            assert_eq!(
                dte.folio.map(Value::from).unwrap(),
                totals["folio"],
                "{name}"
            );
        } else {
            assert_eq!(documents::ledger(&dte), totals, "{name}");
        }

        if expected == golden {
            assert_eq!(actual, expected, "{name}");
        } else {
            // A changed document signs differently: compare the rest and verify ours.
            let mut volatile = vec!["DigestValue", "SignatureValue"];

            if new_stamp {
                volatile.push("FRMT algoritmo=\"SHA1withRSA\"");
            }

            assert_eq!(
                mask(&actual, &volatile),
                mask(&expected, &volatile),
                "{name}"
            );
            check_signatures(&xml, &dte).await?;
        }
    }

    Ok(())
}

fn receiver() -> ReceiverData {
    ReceiverData::new(Rut::from_num(77_777_777), "Cliente")
        .activity("Food")
        .address("Main 1")
        .commune("Santiago")
}

fn line() -> Item {
    Item::new("Bread", 1_000)
}

fn rule(error: &laravel::Error) -> String {
    error.to_string()
}

#[laravel::test(app = documents::app)]
async fn broken_input_is_reported_before_anything_is_written(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    let invoice = || {
        InvoiceBuilder::new()
            .received_by(receiver())
            .add_item(line())
    };
    let cases = [
        (InvoiceBuilder::new().add_item(line()), "receiver"),
        (
            InvoiceBuilder::new().received_by(receiver()),
            "at least one item",
        ),
        (
            InvoiceBuilder::new()
                .received_by(ReceiverData::new(Rut::from_num(77_777_777), "Cliente"))
                .add_item(line()),
            "business activity",
        ),
        (
            InvoiceBuilder::new()
                .received_by(receiver())
                .add_item(line().exempt(true)),
            "document type 34",
        ),
        (
            invoice().add_item(Item::new("A", -1)),
            "must not be negative",
        ),
        (invoice().add_item(Item::new("A", 0)), "greater than zero"),
        (
            invoice().add_item(line().discount_percentage(101)),
            "between 0 and 100",
        ),
        (invoice().for_test_case("nope"), "Invalid test case format"),
        (invoice().as_exempt(Some(-1)), "cannot be negative"),
        (
            invoice()
                .as_exempt(None)
                .global_discount(10, true, Default::default(), None),
            "no taxable amount",
        ),
        (invoice().with_net_amount_indicator(3), "IndMntNeto"),
        (
            invoice().global_discount(-1, false, Default::default(), None),
            "must be positive",
        ),
        (
            invoice().global_discount(101, true, Default::default(), None),
            "greater than 100",
        ),
        (
            invoice().global_discount(5_000, false, Default::default(), None),
            "cannot be negative",
        ),
        (
            (0..60).fold(invoice(), |builder, _| builder.add_item(line())),
            "60 item lines",
        ),
        (
            invoice().add_item(Item::new("x".repeat(81), 1)),
            "items.name",
        ),
    ];

    for (builder, message) in cases {
        let error = builder.clone().build_sync().await.unwrap_err();
        let text = rule(&error);

        assert!(
            text.contains(message) || text.contains("name") && message == "items.name",
            "{message}: {text}"
        );
        assert!(builder.validate().await.is_err());
    }

    let error = CreditNoteBuilder::new()
        .received_by(receiver())
        .add_item(line())
        .build_sync()
        .await
        .unwrap_err();
    assert!(rule(&error).contains("at least one reference"));

    let error = ReceiptBuilder::new()
        .add_item(line().exempt(true))
        .build_sync()
        .await
        .unwrap_err();
    assert!(rule(&error).contains("cannot contain exempt items"));

    for error in [
        DispatchGuideBuilder::new()
            .add_item(line())
            .validate()
            .await,
        PurchaseInvoiceBuilder::new()
            .add_item(line())
            .validate()
            .await,
    ] {
        assert!(error.is_err());
    }

    assert_eq!(SiiDte::query().count().await?, 0);

    for caf in SiiCaf::query().get().await? {
        assert_eq!(caf.folio_current, caf.folio_from, "no folio was used");
    }

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_second_annulment_of_the_same_invoice_is_refused(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let invoice = InvoiceBuilder::new()
        .received_by(receiver())
        .add_item(line())
        .build_sync()
        .await?;
    let note = || {
        CreditNoteBuilder::new()
            .received_by(receiver())
            .add_item(line())
            .annul(&invoice, None)
    };
    let mut first = note().build_sync().await?;
    first.transition_to(DteStatus::Pending).await?;

    let error = note().validate().await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<DteError>(),
        Some(DteError::AlreadyAnnulled(_))
    ));

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn the_optional_blocks_of_a_full_document_pass_the_schema(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let draft = InvoiceBuilder::new()
        .received_by(receiver())
        .add_item(line())
        .draft()
        .await?;
    let mut payload = SiiDtePayload::query()
        .filter(SiiDtePayload::sii_dte_id.eq(draft.id))
        .first_or_fail()
        .await?;
    let mut blocks = payload.blocks();

    blocks.header_other_currency = Some(OtherCurrency {
        currency: "DOLAR USA".to_owned(),
        exchange_rate: Some(800.5),
        net: Some(1.25),
        exempt: None,
        livestock_base: None,
        commercial_margin: None,
        tax: Some(0.2375),
        withheld_taxes: None,
        unretained_tax: None,
        total: 1.4875,
    });
    blocks.subtotals.items = vec![Subtotal {
        description: "Total".to_owned(),
        total: Some(1_190.0),
        detail_lines: Some(vec![1]),
        ..Subtotal::default()
    }];
    blocks.commissions.items = vec![Commission {
        kind: "C".to_owned(),
        description: "Fee".to_owned(),
        net: Some(5),
        exempt: Some(0),
        tax: Some(1),
        ..Commission::default()
    }];
    blocks.emission_georef = Some(GeoRef {
        latitude: "-33.4378".to_owned(),
        longitude: "-70.6505".to_owned(),
        reference_system: 1,
    });
    blocks.timber_handling = Some(TimberHandling {
        origin_commune: 1,
        origin_block: 2,
        origin_property: 3,
        destination_commune: None,
        destination_block: None,
        destination_property: None,
        conaf_plan_code: "P".to_owned(),
        logging_notice: None,
        origin_latitude: "-33".to_owned(),
        origin_longitude: "-70".to_owned(),
        destination_latitude: None,
        destination_longitude: None,
        reference_system: 1,
    });
    payload.set_blocks(blocks);
    // `update!` writes what differs from the loaded row, so it starts from the stored one.
    let mut stored = SiiDtePayload::find_or_fail(payload.id).await?;
    laravel::model::update!(stored {
        header_other_currency: payload.header_other_currency.clone(),
        subtotals: payload.subtotals.clone(),
        commissions: payload.commissions.clone(),
        emission_georef: payload.emission_georef.clone(),
        timber_handling: payload.timber_handling.clone(),
    })
    .await?;

    // Building the draft again keeps the blocks no builder fills.
    let again = draft
        .retry::<laracrust_dte::builders::Invoice>()
        .await?
        .build_sync()
        .await?;
    let xml = again.xml_payload().await?;

    for element in [
        "OtraMoneda",
        "SubTotInfo",
        "Comisiones",
        "GeoRefEmision",
        "ManejoMadera",
    ] {
        assert!(xml.contains(element), "{element}");
    }

    let namespaced = xml.replacen(
        "<DTE version=\"1.0\">",
        "<DTE xmlns=\"http://www.sii.cl/SiiDte\" version=\"1.0\">",
        1,
    );
    XsdValidator::new(None).validate(&XmlDocument::parse(&namespaced)?, "DTE_v10.xsd")?;
    assert_eq!(again.dte_type()?, DteType::Invoice);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn goldens_that_fix_php_are_schema_valid(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let schema = XsdValidator::new(None);

    for name in documents::case_names() {
        let input = documents::read_json(&name, "input.json");
        let kind = input["builder"].as_str().unwrap().to_owned();

        if kind == "receipt" || kind == "invoiceLiquidation" {
            continue;
        }

        documents::reset().await?;
        for previous in input["after"].as_array().into_iter().flatten() {
            documents::compile(&documents::read_json(
                previous.as_str().unwrap(),
                "input.json",
            ))
            .await?;
        }

        let xml = documents::compile(&input).await?.xml_payload().await?;
        let namespaced = xml.replacen(
            "<DTE version=\"1.0\">",
            "<DTE xmlns=\"http://www.sii.cl/SiiDte\" version=\"1.0\">",
            1,
        );

        schema
            .validate(&XmlDocument::parse(&namespaced)?, "DTE_v10.xsd")
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }

    Ok(())
}
