//! Interchange emails: what is stored, refused and answered.

mod common;
#[path = "common/interchange.rs"]
mod interchange;

use interchange::{certification, email, envelope, sii};
use laracrust_dte::certificate::DigitalCertificate;
use laracrust_dte::events::{InboundDteReceived, InboundForgedDteReceived};
use laracrust_dte::mailbox::MAX_XML_BYTES;
use laracrust_dte::models::{SiiDte, SiiInboundDocument, SiiInterchangeLog};
use laracrust_dte::xml::{XmlDocument, sign};
use laracrust_dte::{DteError, InboundDteStatus, process_inbound};
use laravel::event;
use laravel::model::update;
use laravel::prelude::*;

async fn documents() -> laravel::Result<Vec<SiiInboundDocument>> {
    Ok(SiiInboundDocument::query()
        .get()
        .await?
        .into_iter()
        .collect())
}

#[laravel::test(app = certification)]
async fn a_signed_envelope_stores_its_documents_once(_app: Application) -> laravel::Result<()> {
    let http = sii("<CODIGO_ESTADO>0</CODIGO_ESTADO>", 0).await?;
    let events = event::fake();

    let stored = process_inbound(&email("a@vendor", &envelope())).await?;

    assert_eq!(stored.len(), 8);
    assert_eq!(stored[0].status, InboundDteStatus::Received);
    assert_eq!(stored[0].amount_total, 119_000);
    events.assert_dispatched_times::<InboundDteReceived>(8);

    // The same message again asks and writes nothing.
    let asked = http.sent().len();
    assert!(
        process_inbound(&email("a@vendor", &envelope()))
            .await?
            .is_empty()
    );
    assert_eq!(http.sent().len(), asked);

    // Another email with the same documents leaves them alone.
    let mut first = stored[0].clone();
    update!(first {
        status: InboundDteStatus::CommercialAccepted
    })
    .await?;
    assert!(
        process_inbound(&email("b@vendor", &envelope()))
            .await?
            .is_empty()
    );
    let kept = documents().await?;
    assert_eq!(kept.len(), 8);
    assert!(
        kept.iter()
            .any(|d| d.status == InboundDteStatus::CommercialAccepted)
    );
    events.assert_dispatched_times::<InboundDteReceived>(8);

    Ok(())
}

#[laravel::test(app = certification)]
async fn what_sii_denies_is_forged_and_never_answered(_app: Application) -> laravel::Result<()> {
    let http = sii("<CODIGO_ESTADO>2</CODIGO_ESTADO>", 0).await?;
    let events = event::fake();

    let mut stored = process_inbound(&email("a@vendor", &envelope())).await?;

    assert_eq!(stored[0].status, InboundDteStatus::Forged);
    events.assert_dispatched_times::<InboundForgedDteReceived>(8);
    events.assert_not_dispatched::<InboundDteReceived>();
    let certificate = certificate()?;
    let signer = common::rut("11111111-1");
    let refused = stored[0].accept(&signer, "here", &certificate, None).await;
    assert!(refused.is_err());
    assert!(stored[0].reject().await.is_err());
    assert!(
        !http
            .sent()
            .iter()
            .any(|r| r.url().contains("registroreclamodte"))
    );

    Ok(())
}

fn certificate() -> laravel::Result<DigitalCertificate> {
    Ok(laracrust_dte::testing::fake_digital_certificate(
        &common::rut("11111111-1"),
    )?)
}

#[laravel::test(app = certification)]
async fn nothing_is_stored_when_sii_gives_no_verdict(_app: Application) -> laravel::Result<()> {
    let _http = sii("<ESTADO>-1</ESTADO>", 0).await?;

    assert!(
        process_inbound(&email("a@vendor", &envelope()))
            .await
            .is_err()
    );

    assert!(documents().await?.is_empty());
    assert_eq!(SiiInterchangeLog::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = certification)]
async fn hostile_input_is_refused_without_panic(_app: Application) -> laravel::Result<()> {
    let _http = sii("<CODIGO_ESTADO>0</CODIGO_ESTADO>", 0).await?;
    let deep = format!("{}{}", "<a>".repeat(100_000), "</a>".repeat(100_000));
    let cases = [
        String::new(),
        "not xml".to_owned(),
        "<EnvioDTE>".to_owned(),
        "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><a>&x;</a>"
            .to_owned(),
        deep,
        " ".repeat(MAX_XML_BYTES + 1),
        "<Other/>".to_owned(),
        "<EnvioDTE/>".to_owned(),
        "<EnvioDTE><SetDTE ID=\"a\"/></EnvioDTE>".to_owned(),
        "<RespuestaDTE><Resultado ID=\"a\"/></RespuestaDTE>".to_owned(),
        envelope().replacen("<MntTotal>119000", "<MntTotal>119001", 1),
    ];

    for (index, xml) in cases.iter().enumerate() {
        let outcome = process_inbound(&email(&format!("{index}@x"), xml)).await;

        assert!(outcome.is_err(), "case {index}");
        assert!(documents().await?.is_empty(), "case {index}");
    }

    Ok(())
}

/// A signed commercial answer about folio 1 of the type 33.
fn answer(respondee: &str, state: u8) -> laravel::Result<String> {
    let mut xml = XmlDocument::parse(&format!(
        "<RespuestaDTE xmlns=\"http://www.sii.cl/SiiDte\" version=\"1.0\">\n\
         <Resultado ID=\"R1\">\n<Caratula version=\"1.0\">\n\
         <RutResponde>{respondee}</RutResponde>\n<RutRecibe>76123456-0</RutRecibe>\n\
         </Caratula>\n<ResultadoDTE>\n<TipoDTE>33</TipoDTE>\n<Folio>1</Folio>\n\
         <EstadoDTE>{state}</EstadoDTE>\n</ResultadoDTE>\n</Resultado>\n</RespuestaDTE>"
    ))?;
    sign(&mut xml, "R1", &certificate()?)?;

    Ok(xml.to_xml())
}

#[laravel::test(app = certification)]
async fn an_answer_stamps_only_what_that_receiver_got(_app: Application) -> laravel::Result<()> {
    let dte = SiiDte::factory().invoice().create().await?;
    let mut dte = dte;
    update!(dte {
        issuer: common::rut("76123456-0"),
        receiver: common::rut("11111111-1"),
        folio: Some(1_u32),
    })
    .await?;
    let stored = async || SiiDte::find_or_fail(dte.id).await;

    process_inbound(&email("a@x", &answer("22222222-2", 0)?)).await?;
    assert!(stored().await?.acknowledged_at.is_none());

    // 1 is accepted with discrepancies, not a rejection.
    process_inbound(&email("b@x", &answer("11111111-1", 1)?)).await?;
    let accepted = stored().await?;
    assert!(accepted.accepted_at.is_some() && accepted.rejected_at.is_none());
    assert!(accepted.acknowledged_at.is_some());

    process_inbound(&email("c@x", &answer("11111111-1", 2)?)).await?;
    assert!(stored().await?.rejected_at.is_some());

    let tampered = answer("11111111-1", 2)?.replace("<Folio>1", "<Folio>2");
    let error = process_inbound(&email("d@x", &tampered)).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<DteError>(),
        Some(DteError::InvalidSignature(_))
    ));

    Ok(())
}
