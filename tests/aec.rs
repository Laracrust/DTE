//! Cessions and the signed AEC file.

mod common;

#[path = "common/documents.rs"]
mod documents;

use std::fs;
use std::path::PathBuf;

use laracrust_dte::aec::{AecData, compile};
use laracrust_dte::data::CessionData;
use laracrust_dte::encoding::to_latin1;
use laracrust_dte::events::{AecCessionCreated, AecCessionCreating};
use laracrust_dte::models::SiiDte;
use laracrust_dte::xml::{XmlDocument, verify};
use laracrust_dte::{AecStatus, DigitalCertificate, DteError, DteType, Rut};
use laravel::Application;
use laravel::event;
use laravel::model::create;
use laravel::time::civil::Date;
use serde_json::{Value, json};

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path)
}

fn certificate() -> DigitalCertificate {
    let bytes = fs::read(fixture("static/user_password_is_password.pfx")).expect("the fixture");

    DigitalCertificate::from_pkcs12(&bytes, "password").expect("a certificate")
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a string")
}

fn rut(value: &Value) -> Rut {
    Rut::parse(text(value)).expect("a RUT")
}

#[laravel::test(app = documents::app)]
async fn the_goldens_are_reproduced_byte_for_byte(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    for case in ["ground_truth_case_1", "with_debtor_email"] {
        documents::reset().await?;
        let directory = fixture("golden/aec").join(case);
        let input: Value = serde_json::from_slice(&fs::read(directory.join("input.json"))?)?;
        let mut document = documents::read_json("ground_truth_dte_case_1", "input.json");
        document["receiver"]["email"] = input["dte"]["receiver_email"].clone();
        let dte = documents::compile(&document).await?;
        let terms = &input["cession"];
        let mut cession = CessionData::new(
            rut(&terms["assignee_rut"]),
            text(&terms["assignee_name"]),
            text(&terms["assignee_address"]),
            text(&terms["assignee_email"]),
            terms["amount"].as_i64().expect("an amount"),
            text(&terms["last_due_date"]).parse()?,
        );
        cession.terms = terms["terms"].as_str().map(str::to_owned);
        let data = AecData {
            cession,
            receipt_xml: fs::read_to_string(fixture(text(&input["receipt_xml"])))?,
            authorized_signer: rut(&input["authorized_signer"]),
            authorized_name: text(&input["authorized_name"]).to_owned(),
            cedent_email: text(&input["cedent_email"]).to_owned(),
            signed_at: Some(text(&input["signed_at"]).parse()?),
        };
        let dte = SiiDte::find_or_fail(dte.id).await?;

        let xml = compile(&dte, &data, &certificate()).await?;

        let golden = fs::read(directory.join("document.xml"))?;
        assert_eq!(
            String::from_utf8_lossy(&to_latin1(&xml)),
            String::from_utf8_lossy(&golden),
            "{case}"
        );
        assert_eq!(to_latin1(&xml), golden, "{case}");

        let parsed = XmlDocument::parse(&xml)?;
        for id in ["DTECedido-33-1", "Cesion-1-1", "AEC-33-1"] {
            verify(&parsed, Some(id)).expect("the signature verifies");
        }
    }

    Ok(())
}

fn database() -> Application {
    common::configure().refresh_database().create()
}

async fn invoice(kind: DteType) -> laravel::Result<SiiDte> {
    create!(SiiDte {
        issuer: Rut::from_num(11_111_111),
        receiver: Rut::from_num(77_777_777),
        document_type: kind.code() as u8,
        folio: Some(5),
        issued_on: Some("2020-09-27".parse::<Date>()?),
        amount_total: 1_000,
    })
    .await
}

fn refusal(result: laravel::Result<impl std::fmt::Debug>) -> String {
    let error = result.expect_err("a refusal");

    assert!(matches!(
        error.downcast_ref::<DteError>(),
        Some(DteError::InvalidInput(_))
    ));

    error.to_string()
}

#[laravel::test(app = database)]
async fn a_cession_is_stored_pending_with_the_next_number(
    _app: Application,
) -> laravel::Result<()> {
    let events = event::fake();
    let dte = invoice(DteType::Invoice).await?;
    let cede = |dte: &SiiDte| {
        dte.cede()
            .to(Rut::from_num(33_333_333), "Factoring")
            .address("Street 1", "f@example.com")
            .authorized_by(Rut::from_num(11_111_111), "Jane", "jane@example.com")
    };

    let first = cede(&dte).build().await?;
    let second = cede(&dte)
        .amount(400)
        .due_date("2020-10-27".parse()?)
        .terms("x")
        .build()
        .await?;

    assert_eq!((first.cession_number, first.amount_total), (1, 1_000));
    assert_eq!((second.cession_number, second.amount_total), (2, 400));
    assert_eq!(second.status, AecStatus::Pending);
    assert_eq!(second.last_due_on.to_string(), "2020-10-27");
    assert_eq!(second.terms.as_deref(), Some("x"));
    assert_eq!(
        second.data.map(|data| data.0),
        Some(json!({
            "assignee_name": "Factoring",
            "assignee_address": "Street 1",
            "assignee_email": "f@example.com",
            "authorized_signer_rut": Rut::from_num(11_111_111).format_raw(),
            "authorized_signer_name": "Jane",
            "cedent_email": "jane@example.com",
        }))
    );
    events.assert_dispatched_times::<AecCessionCreating>(2);
    events.assert_dispatched_times::<AecCessionCreated>(2);

    Ok(())
}

#[laravel::test(app = database)]
async fn a_cession_that_breaks_a_rule_is_refused(_app: Application) -> laravel::Result<()> {
    let dte = invoice(DteType::Invoice).await?;
    let note = invoice(DteType::CreditNote).await?;
    let complete = |dte: &SiiDte| {
        dte.cede()
            .to(Rut::from_num(33_333_333), "Factoring")
            .address("Street 1", "f@example.com")
            .authorized_by(Rut::from_num(11_111_111), "Jane", "jane@example.com")
    };

    assert!(refusal(dte.cede().build().await).contains("assignee details"));
    assert!(
        refusal(
            dte.cede()
                .to(Rut::from_num(33_333_333), "F")
                .address("a", "b")
                .build()
                .await
        )
        .contains("authorized signer")
    );
    assert!(refusal(complete(&note).build().await).contains("cannot be transferred"));
    assert!(refusal(complete(&dte).amount(1_001).build().await).contains("cannot exceed"));
    assert!(refusal(complete(&dte).amount(-1).build().await).contains("negative"));

    let data = AecData {
        cession: CessionData::new(
            Rut::from_num(33_333_333),
            "F",
            "a",
            "b",
            1,
            "2020-10-27".parse()?,
        ),
        receipt_xml: "<Recibo/>".to_owned(),
        authorized_signer: Rut::from_num(11_111_111),
        authorized_name: "J".to_owned(),
        cedent_email: "c".to_owned(),
        signed_at: None,
    };
    assert!(refusal(compile(&note, &data, &certificate()).await).contains("cannot be transferred"));
    assert!(refusal(compile(&dte, &data, &certificate()).await).contains("compiled DTE"));

    Ok(())
}
