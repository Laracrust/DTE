//! The claim registry.

use laracrust_dte::DteError;
use laracrust_dte::gateways::{ClaimEvent, ReclamoGateway};
use laravel::Application;
use laravel::http::client;

use crate::support::*;

const URL: &str = "https://ws1.sii.cl/WSREGISTRORECLAMODTE/registroreclamodteservice";

fn reply(operation: &str, body: &str) -> String {
    format!(
        "<S:Envelope xmlns:S=\"http://schemas.xmlsoap.org/soap/envelope/\"><S:Body>\
         <ns2:{operation}Response xmlns:ns2=\"http://ws.registroreclamodte.diii.sdi.sii.cl\">\
         <return>{body}</return></ns2:{operation}Response></S:Body></S:Envelope>"
    )
}

fn request_body(operation: &str, action: Option<&str>) -> String {
    let action = action.map_or_else(String::new, |code| format!("<accionDoc>{code}</accionDoc>"));

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <soapenv:Envelope xmlns:soapenv=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         xmlns:ws=\"http://ws.registroreclamodte.diii.sdi.sii.cl\"><soapenv:Body>\
         <ws:{operation}><rutEmisor>76123456</rutEmisor><dvEmisor>0</dvEmisor>\
         <tipoDoc>33</tipoDoc><folio>17</folio>{action}</ws:{operation}></soapenv:Body>\
         </soapenv:Envelope>"
    )
}

#[laravel::test(app = production)]
async fn every_action_sends_its_sii_code(_app: Application) -> laravel::Result<()> {
    let ok = reply(
        "ingresarAceptacionReclamoDoc",
        "<codResp>0</codResp><descResp>OK</descResp>",
    );
    let http = authenticating().with("*registroreclamodteservice", ok);
    let document = inbound_document().await?;

    ReclamoGateway.accept(&document).await?;
    ReclamoGateway.reject(&document).await?;
    ReclamoGateway.reject_goods(&document).await?;
    ReclamoGateway.reject_partial(&document).await?;
    ReclamoGateway.confirm_goods_receipt(&document).await?;

    let sent = http.sent().split_off(2);
    let codes = ["ACD", "RCD", "RFT", "RFP", "ERM"];
    assert_eq!(sent.len(), codes.len());

    for (request, code) in sent.iter().zip(codes) {
        assert_eq!(request.url(), URL);
        assert!(request.has_header("cookie", &format!("TOKEN={TOKEN}")));
        assert!(request.has_header("user-agent", AGENT));
        assert!(request.has_header("soapaction", "\"\""));
        assert_eq!(
            String::from_utf8_lossy(request.body()),
            request_body("ingresarAceptacionReclamoDoc", Some(code))
        );
    }

    Ok(())
}

#[laravel::test(app = production)]
async fn a_refused_claim_and_a_dead_token_are_reported(_app: Application) -> laravel::Result<()> {
    let document = inbound_document().await?;
    let _http = authenticating().with(
        "*registroreclamodteservice",
        reply("ingresarAceptacionReclamoDoc", "<codResp>7</codResp>"),
    );

    let failure = ReclamoGateway.accept(&document).await.unwrap_err();
    assert_eq!(
        failure.to_string(),
        "SII Reclamo WS returned non-zero status 7 for document 76123456-0/17."
    );

    for rejected in [
        client::response().status(401),
        client::response().body(reply("x", "<codResp>001</codResp>")),
    ] {
        laravel::cache::flush().await?;
        let http = authenticating().with("*registroreclamodteservice", rejected);
        let failure = ReclamoGateway.accept(&document).await.unwrap_err();

        assert!(matches!(
            failure.downcast_ref::<DteError>(),
            Some(DteError::TokenInvalid(_))
        ));
        http.assert_sent_count(6);
    }

    Ok(())
}

#[laravel::test(app = production)]
async fn the_registry_queries_are_read(_app: Application) -> laravel::Result<()> {
    let history = reply(
        "listarEventosHistDoc",
        "<codResp>15</codResp><descResp>Listado</descResp><listaEventosDoc>\
         <codEvento>ACD</codEvento><descEvento>Acepta</descEvento>\
         <rutResponsable>46000066</rutResponsable><dvResponsable>6</dvResponsable>\
         <fechaEvento>29-12-2016 12:05:36</fechaEvento></listaEventosDoc>",
    );
    let document = inbound_document().await?;
    let http = authenticating().with("*registroreclamodteservice", history);

    let answer = ReclamoGateway.history(&document).await?;

    assert_eq!((answer.code, answer.description.as_str()), (15, "Listado"));
    assert_eq!(
        answer.events,
        [ClaimEvent {
            code: "ACD".to_owned(),
            description: "Acepta".to_owned(),
            responsible_rut: "46000066".to_owned(),
            responsible_digit: "6".to_owned(),
            date: "29-12-2016 12:05:36".to_owned(),
        }]
    );
    assert_eq!(
        String::from_utf8_lossy(http.sent().pop().unwrap().body()),
        request_body("listarEventosHistDoc", None)
    );

    let http = authenticating().with(
        "*registroreclamodteservice",
        reply("consultarDocDteCedible", "<codResp>23</codResp>"),
    );
    assert_eq!(ReclamoGateway.assignability(&document).await?.code, 23);
    assert_eq!(
        String::from_utf8_lossy(http.sent().pop().unwrap().body()),
        request_body("consultarDocDteCedible", None)
    );

    let http = authenticating().with(
        "*registroreclamodteservice",
        reply("consultarFechaRecepcionSii", "06-08-2026 10:30:00"),
    );
    assert_eq!(
        ReclamoGateway.reception_date(&document).await?,
        "06-08-2026 10:30:00"
    );
    assert_eq!(
        String::from_utf8_lossy(http.sent().pop().unwrap().body()),
        request_body("consultarFechaRecepcionSii", None)
    );

    Ok(())
}

#[laravel::test(app = testing)]
async fn claims_do_nothing_outside_sii_environments(_app: Application) -> laravel::Result<()> {
    let http = client::fake();

    ReclamoGateway.accept(&inbound_document().await?).await?;
    let failure = ReclamoGateway
        .history(&inbound_document().await?)
        .await
        .unwrap_err();
    assert!(matches!(
        failure.downcast_ref::<DteError>(),
        Some(DteError::NoSiiEndpoint(_))
    ));
    http.assert_nothing_sent();

    Ok(())
}
