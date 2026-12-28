//! Drives the builders with the inputs of the PHP goldens.

#![allow(dead_code)] // Each test target uses only some helpers.

use std::fs;
use std::path::PathBuf;

use laracrust_dte::builders::{
    CorrectionTarget, CreditNote, CreditNoteBuilder, DebitNoteBuilder, DispatchGuideBuilder,
    DocumentBuilder, DocumentKind, InvoiceBuilder, InvoiceLiquidationBuilder,
    PurchaseInvoiceBuilder, ReceiptBuilder,
};
use laracrust_dte::models::{SiiDte, SiiDtePayload};
use laracrust_dte::{
    CompanyData, DteConfig, DteType, IssuerData, Item, ModifierTarget, PaymentTermData,
    ReceiverData, ReferenceData, Rut, caf,
};
use laravel::Application;
use laravel::db;
use laravel::storage;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use serde_json::{Value, json};

const PFX: &[u8] = include_bytes!("../fixtures/static/user_password_is_password.pfx");

/// The company of the goldens.
pub fn golden_issuer() -> IssuerData {
    IssuerData::new(Rut::from_num(11_111_111), "EJEMPLO S.A.")
        .activity("Insumos de Computacion")
        .activity_code("31341")
        .address("Teatinos 120, Piso 4")
        .commune("Santiago")
        .resolution("2020-07-31", 0)
}

/// An application with the company and certificate of the goldens.
pub fn app() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(CompanyData::new(golden_issuer()));
        })
        .refresh_database()
        .create()
}

/// Freezes the clock where PHP froze it, puts the certificate on the disk and stores the CAFs.
pub async fn prepare(app: &Application) -> laravel::Result<()> {
    app.travel_to(
        "2020-09-27T18:37:31-03:00"
            .parse::<Timestamp>()
            .expect("a moment"),
    );
    storage::fake("local")?
        .put("dte/certificate.p12", PFX)
        .await?;
    seed_cafs().await
}

/// Stores the eight CAFs of the goldens.
pub async fn seed_cafs() -> laravel::Result<()> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");

    for kind in [33, 39, 56, 61] {
        caf::store_file(fixtures.join(format!("static/autorizacion{kind}.xml"))).await?;
    }
    for kind in [34, 43, 46, 52] {
        caf::store_file(fixtures.join(format!("caf/caf{kind}.xml"))).await?;
    }

    Ok(())
}

/// Empties the tables, so that the next case starts like a new database.
pub async fn reset() -> laravel::Result<()> {
    db::default_connection()?
        .schema()
        .without_foreign_key_constraints(async |_| {
            for table in [
                "sii_dte_references",
                "sii_dte_payloads",
                "sii_dtes",
                "sii_cafs",
            ] {
                db::table(table).truncate().await?;
            }

            Ok(())
        })
        .await?;

    seed_cafs().await
}

/// The golden directory of a case.
pub fn case_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden/documents")
        .join(name)
}

/// Every case name.
pub fn case_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(case_dir(""))
        .expect("the goldens can be listed")
        .map(|entry| {
            entry
                .expect("the golden can be listed")
                .file_name()
                .into_string()
                .expect("an ASCII name")
        })
        .collect();

    names.sort();
    names
}

pub fn read_json(name: &str, file: &str) -> Value {
    serde_json::from_slice(&fs::read(case_dir(name).join(file)).expect("the golden exists"))
        .expect("the golden is JSON")
}

fn moment(value: &Value) -> DateTime {
    value.as_str().expect("a moment").parse().expect("a moment")
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn item(value: &Value) -> Item {
    serde_json::from_value(value.clone()).expect("an item")
}

fn issuer_of(value: &Value) -> IssuerData {
    let mut value = value.clone();

    value
        .as_object_mut()
        .expect("an object")
        .retain(|_, field| !field.is_null());

    serde_json::from_value(value).expect("an issuer")
}

/// The calls every builder has, in the order the goldens README gives.
fn common<K: DocumentKind>(mut builder: DocumentBuilder<K>, input: &Value) -> DocumentBuilder<K> {
    builder = builder.issued_by(issuer_of(&input["issuer"]));

    if !input["receiver"].is_null() {
        let receiver: ReceiverData =
            serde_json::from_value(input["receiver"].clone()).expect("a receiver");
        builder = builder.received_by(receiver);
    }

    builder.issued_on(moment(&input["issued_on"]).date())
}

fn lines<K: DocumentKind>(mut builder: DocumentBuilder<K>, input: &Value) -> DocumentBuilder<K> {
    for value in input["items"].as_array().expect("items") {
        builder = builder.add_item(item(value));
    }

    for modifier in input["global_modifiers"].as_array().into_iter().flatten() {
        let target = ModifierTarget::from_code(modifier["target"].as_u64().unwrap_or(0) as u32)
            .expect("a target");
        let value = modifier["value"].as_f64().expect("a value");
        let percent = modifier["is_percent"].as_bool().unwrap_or(false);
        let description = modifier["description"].as_str();

        builder = if modifier["kind"] == "discount" {
            builder.global_discount(value, percent, target, description)
        } else {
            builder.global_surcharge(value, percent, target, description)
        };
    }

    if let Some(case) = input["test_case"].as_str() {
        builder = builder.for_test_case(case);
    }

    builder
}

/// The calls that come after the corrections.
fn tail<K: DocumentKind>(mut builder: DocumentBuilder<K>, input: &Value) -> DocumentBuilder<K> {
    for value in input["references"].as_array().into_iter().flatten() {
        let reference: ReferenceData = serde_json::from_value(value.clone()).expect("a reference");
        builder = builder.add_reference(reference);
    }

    if let Some(common_use) = input["common_use_iva"].as_bool() {
        builder = builder.with_common_use_iva(common_use);
    }
    if let Some(indicator) = input["net_amount_indicator"].as_i64() {
        builder = builder.with_net_amount_indicator(indicator);
    }
    if let Some(amount) = input["non_billable"].as_i64() {
        builder = builder.non_billable_amount(amount);
    }

    builder
}

fn correction(input: &Value) -> Option<(&str, CorrectionTarget, &str)> {
    let value = input.get("correction")?;
    let kind = DteType::from_code(value["document_type"].as_u64()? as u32)?;
    let date = text(&value["date"]).get(..10)?.parse().ok()?;

    Some((
        text(&value["method"]),
        (kind, text(&value["folio"]), date).into(),
        text(&value["reason"]),
    ))
}

fn invoice(input: &Value) -> InvoiceBuilder {
    let mut builder = common(InvoiceBuilder::new(), input);

    if let Some(exempt) = input.get("exempt") {
        builder = builder.as_exempt(exempt["amount"].as_i64());
    }

    builder = tail(lines(builder, input), input);

    if let Some(term) = input.get("payment_term") {
        let term: PaymentTermData = serde_json::from_value(term.clone()).expect("a payment term");
        builder = builder.add_payment_term(term);
    }

    builder
}

fn guide(input: &Value) -> DispatchGuideBuilder {
    let mut builder = tail(
        lines(common(DispatchGuideBuilder::new(), input), input),
        input,
    );
    let Some(t) = input.get("transport") else {
        return builder;
    };
    let rut = |value: &Value| Rut::parse(text(value)).expect("a RUT");

    if let Some(motive) = t["motive"].as_i64() {
        builder = builder.transfer_motive(motive);
    }
    if let Some(dispatch) = t["dispatch_type"].as_i64() {
        builder = builder.dispatch_type(dispatch);
    }
    if let Some(plate) = t["vehicle_plate"].as_str() {
        builder = builder.with_vehicle(plate, t["trailer_plate"].as_str());
    }
    if !t["carrier_rut"].is_null() {
        builder = builder.with_carrier(rut(&t["carrier_rut"]));
    }
    if !t["driver_rut"].is_null() {
        builder = builder.with_driver(rut(&t["driver_rut"]), text(&t["driver_name"]));
    }
    if let Some(address) = t["destination_address"].as_str() {
        builder = builder.to_destination(
            address,
            text(&t["destination_commune"]),
            t["destination_city"].as_str(),
        );
    }
    if !t["departure_at"].is_null() {
        let arrival = (!t["arrival_at"].is_null()).then(|| moment(&t["arrival_at"]));
        builder = builder.with_transport_schedule(moment(&t["departure_at"]), arrival);
    }

    builder
}

/// Compiles the draft of `builder` after hydrating it again with `rebuild`.
async fn finish<K: DocumentKind>(
    builder: DocumentBuilder<K>,
    input: &Value,
) -> laravel::Result<SiiDte> {
    let Some(rebuild) = input.get("rebuild") else {
        return builder.build_sync().await;
    };
    let draft = builder.draft().await?;
    let mut again: DocumentBuilder<K> = draft.retry().await?;

    for value in rebuild["add_items"].as_array().expect("items") {
        again = again.add_item(item(value));
    }

    again.build_sync().await
}

/// Compiles one case.
pub async fn compile(input: &Value) -> laravel::Result<SiiDte> {
    match text(&input["builder"]) {
        "invoice" => finish(invoice(input), input).await,
        "receipt" => {
            let builder = tail(lines(common(ReceiptBuilder::new(), input), input), input);
            finish(builder, input).await
        }
        "creditNote" => {
            let mut builder: DocumentBuilder<CreditNote> =
                lines(common(CreditNoteBuilder::new(), input), input);
            if let Some((method, target, reason)) = correction(input) {
                builder = match method {
                    "annul" => builder.annul(target, reason),
                    "amend" => builder.amend(target, reason),
                    "discount" => builder.discount(target, reason),
                    other => panic!("unknown correction {other}"),
                };
            }
            finish(tail(builder, input), input).await
        }
        "debitNote" => {
            let mut builder = lines(common(DebitNoteBuilder::new(), input), input);
            if let Some((method, target, reason)) = correction(input) {
                builder = match method {
                    "annul" => builder.annul(target, reason),
                    "amend" => builder.amend(target, reason),
                    "charge" => builder.charge(target, reason),
                    other => panic!("unknown correction {other}"),
                };
            }
            finish(tail(builder, input), input).await
        }
        "dispatchGuide" => finish(guide(input), input).await,
        "invoiceLiquidation" => {
            let builder = tail(
                lines(common(InvoiceLiquidationBuilder::new(), input), input),
                input,
            );
            finish(builder, input).await
        }
        "purchaseInvoice" => {
            let builder = tail(
                lines(common(PurchaseInvoiceBuilder::new(), input), input),
                input,
            );
            finish(builder, input).await
        }
        other => panic!("unknown builder {other}"),
    }
}

/// The stored blocks of a document, as JSON.
pub async fn blocks(dte: &SiiDte) -> laravel::Result<Value> {
    let payload = SiiDtePayload::query()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first_or_fail()
        .await?;

    Ok(serde_json::to_value(payload.blocks())?)
}

/// The ledger columns of a document, in the shape of `totals.json`.
pub fn ledger(dte: &SiiDte) -> Value {
    json!({
        "folio": dte.folio,
        "document_type": dte.document_type,
        "amount_net": dte.amount_net,
        "amount_exempt": dte.amount_exempt,
        "amount_taxes": dte.amount_taxes,
        "amount_total": dte.amount_total,
        "taxes": dte.taxes.as_ref().map(|taxes| &taxes.0),
        "iva_common_use": dte.iva_common_use,
    })
}
