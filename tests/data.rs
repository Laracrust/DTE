//! Data round trips through the PHP `toArray()` shape, and their validation.

mod common;

use common::{issuer, rut};
use laracrust_dte::validation::rules;
use laracrust_dte::{
    ActivityCode, DteType, GlobalModifierData, IecvTrackStatus, IssuerData, Item, ModifierTarget,
    PaymentTermData, ReceiverData, ReferenceData, ReferenceDocumentType, ReferenceType, Taxes,
    Token, TrackStatus, TransportData,
};
use laravel::validation::InvalidInput;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Asserts that JSON reads into the type and writes back byte for byte.
fn assert_round_trip<T: DeserializeOwned + Serialize>(json: &str) -> T {
    let data: T = serde_json::from_str(json).expect("the JSON is valid");

    assert_eq!(serde_json::to_string(&data).unwrap(), json);

    data
}

fn assert_broken<T: std::fmt::Debug>(result: Result<T, InvalidInput>, key: &str) {
    let errors = result.expect_err("validation fails");

    assert!(errors.errors().contains_key(key), "{key}: {errors:?}");
}

#[test]
fn every_data_type_round_trips_the_php_array() {
    let item: Item = assert_round_trip(concat!(
        r#"{"name":"Widget","unit_price":1000,"quantity":2.5,"description":"A widget","#,
        r#""unit":"UN","code":"W1","code_type":"INT1","discount_percentage":0,"#,
        r#""discount_amount":null,"exempt":false,"taxes":[]}"#,
    ));
    assert_eq!(item.quantity, 2.5);

    let issuer: IssuerData = assert_round_trip(concat!(
        r#"{"rut":"760000000","name":"Test Corp","activity":"Commerce","activity_code":"6201","#,
        r#""address":"Main St","commune":"Santiago","resolution_date":"2024-01-01","#,
        r#""resolution_number":1,"city":null,"telephone":null,"email":null,"branch":null}"#,
    ));
    assert_eq!(issuer.activity_code, ActivityCode::from("6201"));

    assert_round_trip::<ReceiverData>(concat!(
        r#"{"rut":"760000000","name":"Test Corp","activity":"Commerce","#,
        r#""email":"test@example.com","address":null,"commune":null,"city":null}"#,
    ));
    assert_round_trip::<GlobalModifierData>(
        r#"{"type":"D","value_type":"%","value":10,"target":0,"description":null}"#,
    );
    assert_round_trip::<PaymentTermData>(r#"{"condition":"2","expiration_date":"2026-08-13"}"#);
    assert_round_trip::<ReferenceData>(concat!(
        r#"{"document_type":33,"folio":"1","date":"2024-01-15","reason":"test","#,
        r#""reference_code":1}"#,
    ));
    assert_round_trip::<TransportData>(concat!(
        r#"{"vehicle_plate":"ABCD12","trailer_plate":null,"carrier_rut":"761920839","#,
        r#""driver_rut":null,"driver_name":"Juan Perez","destination_address":"Av 123","#,
        r#""destination_commune":"Santiago","destination_city":"Santiago","#,
        r#""departure_at":"2026-08-13 10:00:00","arrival_at":null}"#,
    ));
    assert_round_trip::<Token>(r#"{"value":"foo","expires_at":1800000000}"#);
}

#[test]
fn missing_and_unreadable_values_read_like_php() {
    let item: Item = serde_json::from_value(json!({"name": "Widget", "unit_price": 1000})).unwrap();
    assert_eq!(item, Item::new("Widget", 1000));

    let modifier: GlobalModifierData =
        serde_json::from_value(json!({"type": "D", "value_type": "$", "value": 100})).unwrap();
    assert_eq!(modifier.target, 0);

    let transport: TransportData = serde_json::from_value(json!({
        "carrier_rut": "not-a-rut",
        "departure_at": "not-a-date",
        "arrival_at": "",
    }))
    .unwrap();
    assert_eq!(transport, TransportData::new());

    for date in ["not-a-date", ""] {
        let reference: ReferenceData =
            serde_json::from_value(json!({"document_type": "33", "folio": "1", "date": date}))
                .unwrap();
        assert_eq!(reference.date, None);
        assert_eq!(
            reference.document_type,
            ReferenceDocumentType::from(DteType::Invoice)
        );
    }

    let reference: ReferenceData = serde_json::from_value(json!({"document_type": "SET"})).unwrap();
    assert_eq!(
        reference.document_type,
        ReferenceDocumentType::from(ReferenceType::TestSet)
    );
}

#[test]
fn taxes_keep_their_order_and_php_shape() {
    let item = Item::new("Retention", 100).tax(27, 100).tax(15, 1710);
    let value = serde_json::to_value(&item).unwrap();

    assert_eq!(value["taxes"].to_string(), r#"{"27":100,"15":1710}"#);

    let read: Item = serde_json::from_value(value).unwrap();
    assert_eq!(
        read.taxes.iter().collect::<Vec<_>>(),
        [(27, 100), (15, 1710)]
    );
    assert_eq!(
        serde_json::from_value::<Taxes>(Value::Array(Vec::new())).unwrap(),
        Taxes::default()
    );
}

#[test]
fn a_line_amount_applies_the_discount_and_rounds_half_up() {
    assert_eq!(Item::new("A", 1000.5).calculate_amount(), 1001);
    assert_eq!(
        Item::new("A", 1000)
            .quantity(2)
            .discount_percentage(10)
            .discount_amount(5)
            .calculate_amount(),
        1800
    );
    assert_eq!(
        Item::new("A", 1000).discount_amount(100).calculate_amount(),
        900
    );
    assert_eq!(
        Item::new("A", 1000)
            .discount_amount(-100)
            .calculate_amount(),
        1000
    );
}

#[laravel::test(app = common::create)]
async fn a_token_expires(_app: laravel::Application) {
    let now = laravel::now().timestamp().as_second();

    assert!(Token::new("foo", 0).is_expired());
    assert!(Token::new("foo", now + 60).is_not_expired());
    assert!(!format!("{:?}", Token::new("hunter2", 0)).contains("hunter2"));
}

#[test]
fn track_statuses_classify_the_sii_states() {
    let status = TrackStatus::from_response(json!({"estado": "EPR"}));

    assert!(status.is_processed() && !status.is_processing() && !status.is_rejected());
    assert_eq!(status.retry_after, 10);
    assert_eq!(TrackStatus::from_response(json!({})).status, "UNKNOWN");
    assert!(TrackStatus::from_response(json!({"estado": "SOK"})).is_processing());
    assert!(TrackStatus::from_response(json!({"estado": "RPT"})).is_rejected());

    assert!(IecvTrackStatus::new("EPR").is_accepted());
    assert!(IecvTrackStatus::new("PRD").is_processing());
    assert!(IecvTrackStatus::new("RSC").is_rejected());
    assert!(IecvTrackStatus::new("ZZZ").is_unknown());
    assert!(!IecvTrackStatus::new("EPR").has_book_errors());
}

#[test]
fn valid_data_passes() {
    issuer().validate().unwrap();
    issuer()
        .activity_code(vec!["620100", "620200"])
        .validate()
        .unwrap();
    ReceiverData::new(rut("76.987.654-5"), "Receiver Corp")
        .validate()
        .unwrap();
    Item::new("Item", 1000.0).quantity(2).validate().unwrap();
    Item::new("Retention", 100.0)
        .quantity(0)
        .tax(15, 1710)
        .validate()
        .unwrap();
    ReferenceData::new(DteType::Invoice, "100")
        .date("2026-08-15".parse().unwrap())
        .reason("Anula documento")
        .reference_code(1)
        .validate()
        .unwrap();
    GlobalModifierData::new("D", "%", 10)
        .description("Descuento 10%")
        .target(ModifierTarget::Exempt)
        .validate()
        .unwrap();
    PaymentTermData::new("2", "2026-09-13".parse().unwrap())
        .validate()
        .unwrap();
    TransportData::new()
        .vehicle_plate("AB1234")
        .carrier_rut(rut("76.123.456-0"))
        .driver_rut(rut("76.987.654-5"))
        .departure_at("2026-09-13 10:00:00".parse().unwrap())
        .validate()
        .unwrap();
}

#[test]
fn invalid_data_names_the_field() {
    let long = "A".repeat(101);

    assert_broken(
        IssuerData::new(rut("76.123.456-0"), &long).validate(),
        "name",
    );
    assert_broken(issuer().activity("").validate(), "activity");
    let mut wrong = issuer();
    wrong.rut = rut("76.123.456-7");
    assert_broken(wrong.validate(), "rut");
    assert_broken(
        issuer().resolution("1999-01-01", 1).validate(),
        "resolution_date",
    );
    assert_broken(
        issuer().resolution("2024-13-01", 1).validate(),
        "resolution_date",
    );
    assert_broken(
        issuer()
            .activity_code(vec!["1", "2", "3", "4", "5"])
            .validate(),
        "activity_code",
    );
    assert_broken(issuer().activity_code("abc").validate(), "activity_code");
    assert_broken(issuer().activity_code("").validate(), "activity_code");

    assert_broken(Item::new("A".repeat(81), 100).validate(), "name");
    assert_broken(Item::new("Item", 100).quantity(-1).validate(), "quantity");
    assert_broken(
        Item::new("Item", 100).quantity(0.000_000_1).validate(),
        "quantity",
    );
    assert_broken(Item::new("Item", f64::NAN).validate(), "unit_price");
    assert_broken(
        Item::new("Item", 100)
            .tax(15, 1)
            .tax(16, 1)
            .tax(17, 1)
            .validate(),
        "taxes",
    );
    assert_broken(Item::new("Item", 100).tax(15, -1).validate(), "taxes.15");

    assert_broken(
        ReferenceData::new(DteType::Invoice, "F".repeat(19)).validate(),
        "folio",
    );
    assert_broken(
        ReferenceData::new(DteType::Invoice, "1")
            .reference_code(4)
            .validate(),
        "reference_code",
    );
    assert_broken(GlobalModifierData::new("X", "%", 10).validate(), "type");
    assert_broken(
        GlobalModifierData::new("D", "#", 10).validate(),
        "value_type",
    );
    assert_broken(GlobalModifierData::new("D", "%", 0).validate(), "value");
    assert_broken(GlobalModifierData::new("D", "%", 1.005).validate(), "value");
    let mut modifier = GlobalModifierData::new("D", "%", 10);
    modifier.target = 9;
    assert_broken(modifier.validate(), "target");
    assert_broken(
        PaymentTermData::new("Credit", "2026-09-13".parse().unwrap()).validate(),
        "condition",
    );
    assert_broken(
        TransportData::new().vehicle_plate("TOOLONGPL").validate(),
        "vehicle_plate",
    );
    assert_broken(
        TransportData::new()
            .carrier_rut(rut("76.123.456-7"))
            .validate(),
        "carrier_rut",
    );
    assert_broken(
        ReceiverData::new(rut("76.987.654-5"), &long).validate(),
        "name",
    );
    assert_broken(
        rules::check(&json!({"net": -5, "total": -1}), rules::TOTALS),
        "net",
    );
}

/// The payload of the PHP `DocumentValidatorTest`.
fn payload() -> Value {
    json!({
        "header_id_doc": {
            "document_type": 33,
            "issued_on": "2026-08-15",
            "payment": {"condition": "2", "expiration_date": "2026-09-13"},
        },
        "header_issuer": {
            "rut": "761234560",
            "name": "Test Company",
            "activity": "Software",
            "activity_code": ["620200"],
            "address": "Main St",
            "commune": "Santiago",
            "resolution_date": "2025-01-01",
            "resolution_number": 1,
        },
        "header_receiver": {"rut": "769876545", "name": "Receiver Corp"},
        "header_transport": {"vehicle_plate": "AB1234"},
        "header_totals": {"taxes": [], "net": 1000, "exempt": 0, "tax": 190, "total": 1190},
        "detail_items": {
            "items": [{"name": "Item", "unit_price": 1000.0, "quantity": 1.0, "exempt": false}],
        },
        "references": {"items": []},
        "global_modifiers": {"items": []},
    })
}

/// Sets the value at a dot-separated path, or removes it for `None`.
fn mutate(path: &str, value: Option<Value>) -> Value {
    let mut payload = payload();
    let (parent, leaf) = path.rsplit_once('.').unwrap_or(("", path));
    let mut node = &mut payload;

    for segment in parent.split('.').filter(|segment| !segment.is_empty()) {
        node = match segment.parse::<usize>() {
            Ok(index) => &mut node[index],
            Err(_) => &mut node[segment],
        };
    }

    match value {
        Some(value) => node[leaf] = value,
        None => {
            node.as_object_mut().unwrap().remove(leaf);
        }
    }

    payload
}

#[test]
fn a_whole_document_is_checked_block_by_block() {
    rules::check_document(&payload()).unwrap();
    rules::check_document(&mutate("detail_items.items.0.quantity", Some(json!(0.0)))).unwrap();
    rules::check_document(&mutate("header_transport", None)).unwrap();

    assert_broken(
        rules::check_document(&mutate("header_issuer", None)),
        "header_issuer",
    );

    for (path, value) in [
        ("header_id_doc.document_type", json!(1)),
        ("header_id_doc.issued_on", json!("1999-12-31")),
        ("header_totals.net", json!(-1)),
        ("header_id_doc.ind_traslado", json!(99)),
        ("header_id_doc.payment.condition", json!("Credit")),
        ("header_issuer.rut", json!("76.123.456-7")),
        ("header_issuer.name", json!("A".repeat(101))),
        ("header_issuer.commune", json!("A".repeat(21))),
        ("header_issuer.resolution_number", json!(1_234_567)),
        ("header_receiver.rut", json!("76.987.654-3")),
        ("detail_items.items.0.quantity", json!(-1.0)),
        ("header_transport.vehicle_plate", json!("TOOLONGPL")),
        ("header_transport.carrier_rut", json!("76.123.456-7")),
    ] {
        assert_broken(rules::check_document(&mutate(path, Some(value))), path);
    }

    assert_broken(
        rules::check_document(&mutate("detail_items.items.0.name", None)),
        "detail_items.items.0.name",
    );
    assert_broken(
        rules::check_document(&mutate(
            "references",
            Some(json!({"items": [{"document_type": 33}]})),
        )),
        "references.items.0.folio",
    );
    assert_broken(
        rules::check_document(&mutate(
            "global_modifiers",
            Some(json!({"items": [{"type": "X", "value_type": "%", "value": 10}]})),
        )),
        "global_modifiers.items.0.type",
    );
}

#[test]
fn a_received_boleta_upload_is_still_processing() {
    let state = |code: &str| TrackStatus::from_response(json!({ "estado": code }));

    // knowledge/documentation/boleta_openapi.yaml: REC is "Envio recibido".
    assert!(state("REC").is_processing() && !state("REC").is_rejected());
    for code in ["RSC", "RCT"] {
        assert!(state(code).is_rejected(), "{code}");
    }
}
