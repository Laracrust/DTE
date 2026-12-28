//! REST authentication and the boleta API.

use laracrust_dte::DteError;
use laracrust_dte::gateways::{BoletaRestGateway, RestAuthGateway};
use laravel::Application;
use laravel::http::client::{self, HttpFake};
use serde_json::json;

use crate::support::*;

const SIGNED: &str = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<A>Ni\u{f1}o</A>";
const SEED_XML: &str = "<RESPUESTA><RESP_BODY><SEMILLA>030530912198</SEMILLA></RESP_BODY>\
     <RESP_HDR><ESTADO>00</ESTADO></RESP_HDR></RESPUESTA>";
const TOKEN_XML: &str = "<RESPUESTATOKEN><TOKEN>SECRET-TOKEN</TOKEN></RESPUESTATOKEN>";

fn authenticating_rest() -> HttpFake {
    client::fake()
        .with("*boleta.electronica.semilla", SEED_XML)
        .with("*boleta.electronica.token", TOKEN_XML)
}

fn golden(path: &str) -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/golden/");

    std::fs::read_to_string(format!("{root}{path}")).unwrap()
}

/// PHP bug: it signs `#GetToken` beside the root (not well formed) and strips the line breaks of
/// `SignedInfo` after signing, so its signature never verifies. The valid form sent instead is
/// the enveloped signature of the SOAP golden: same seed, key and certificate.
#[laravel::test(app = production)]
async fn rest_authentication_sends_the_valid_form_of_the_php_request(
    _app: Application,
) -> laravel::Result<()> {
    let http = authenticating_rest();

    let token = RestAuthGateway.fetch_token(&issuer(), None).await?;

    assert_eq!(token, TOKEN);
    let [seed, exchange] = http.sent().try_into().unwrap();
    assert_eq!(
        seed.url(),
        "https://api.sii.cl/recursos/v1/boleta.electronica.semilla"
    );
    assert_eq!(seed.method().as_str(), "GET");
    assert!(seed.has_header("user-agent", AGENT));
    assert_eq!(
        exchange.url(),
        "https://api.sii.cl/recursos/v1/boleta.electronica.token"
    );
    assert_eq!(exchange.method().as_str(), "POST");
    assert!(exchange.has_header("content-type", "application/xml"));
    assert!(exchange.has_header("user-agent", AGENT));

    let body = String::from_utf8_lossy(exchange.body()).into_owned();
    assert_eq!(body, golden("seed/soap/document.xml"));

    // The PHP golden carries the same certificate and seed in its broken layout.
    let php = golden("seed/rest/document.xml");
    let certificate = |xml: &str| {
        let (_, rest) = xml.split_once("<X509Certificate>").unwrap();
        rest.split_once('<').unwrap().0.to_owned()
    };
    assert_eq!(certificate(&body), certificate(&php));
    assert!(php.contains("</getToken><Signature"));
    assert!(body.contains("<Semilla>030530912198</Semilla></item><Signature"));

    Ok(())
}

#[laravel::test(app = production)]
async fn every_authentication_failure_is_named(_app: Application) -> laravel::Result<()> {
    let cases = [
        (500, SEED_XML, 200, "Failed to get seed from SII."),
        (200, "<ROOT/>", 200, "Invalid seed response from SII."),
        (200, SEED_XML, 502, "Failed to get token from SII."),
        (200, SEED_XML, 200, "Invalid token response from SII."),
    ];

    for (seed_status, seed, token_status, message) in cases {
        let _http = client::fake()
            .with(
                "*semilla",
                client::response().status(seed_status).body(seed),
            )
            .with(
                "*token",
                client::response().status(token_status).body("<ROOT/>"),
            );
        let failure = RestAuthGateway
            .fetch_token(&issuer(), None)
            .await
            .unwrap_err();

        assert_eq!(failure.to_string(), message);
    }

    Ok(())
}

#[laravel::test(app = without_certificate)]
async fn rest_authentication_needs_a_certificate(_app: Application) -> laravel::Result<()> {
    let _http = authenticating_rest();
    let failure = RestAuthGateway
        .fetch_token(&issuer(), None)
        .await
        .unwrap_err();

    assert_eq!(
        failure.to_string(),
        "No digital certificate resolved for issuer 76123456-0"
    );

    Ok(())
}

#[laravel::test(app = testing)]
async fn the_boleta_api_is_faked_outside_sii_environments(
    _app: Application,
) -> laravel::Result<()> {
    let http = client::fake();
    let envelope = envelope().await?;
    let fake = json!({ "estado": "REC", "glosa": "Faked status" });

    assert_eq!(
        RestAuthGateway.fetch_token(&issuer(), None).await?,
        "fake-token"
    );
    assert_eq!(
        BoletaRestGateway.upload(&envelope, SIGNED).await?,
        format!("fake-track-id-{}", envelope.id)
    );
    let status = BoletaRestGateway.track_status(&envelope).await?;
    assert_eq!((status.status.as_str(), &status.raw), ("REC", &fake));
    let status = BoletaRestGateway.document_status(&dte().await?).await?;
    assert_eq!(status, fake);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = production)]
async fn a_receipt_envelope_is_posted_to_the_upload_host(_app: Application) -> laravel::Result<()> {
    let http = authenticating_rest().with("*envio", json!({ "trackid": 1014 }));

    let track = BoletaRestGateway.upload(&envelope().await?, SIGNED).await?;

    assert_eq!(track, "1014");
    let request = http.sent().pop().unwrap();
    assert_eq!(
        request.url(),
        "https://rahue.sii.cl/recursos/v1/boleta.electronica.envio"
    );
    assert_eq!(request.method().as_str(), "POST");
    assert!(request.has_header("cookie", &format!("TOKEN={TOKEN}")));
    assert!(request.has_header("user-agent", AGENT));
    assert_eq!(
        request.data(),
        json!({
            "rutSender": "12345678",
            "dvSender": "5",
            "rutCompany": "76123456",
            "dvCompany": "0",
        })
    );
    let [file] = request.files() else {
        panic!("one file")
    };
    assert_eq!(file.name(), "archivo");
    assert_eq!(file.file_name(), "envio.xml");
    assert_eq!(file.content_type(), "application/xml");
    assert_eq!(
        file.contents(),
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<A>Ni\xf1o</A>"
    );

    Ok(())
}

#[laravel::test(app = certification)]
async fn certification_uploads_to_pangal(_app: Application) -> laravel::Result<()> {
    let http = authenticating_rest().with("*envio", json!({ "trackid": "9" }));

    BoletaRestGateway.upload(&envelope().await?, SIGNED).await?;

    http.assert_sent(|request| {
        request.url() == "https://pangal.sii.cl/recursos/v1/boleta.electronica.envio"
    });
    http.assert_sent(|request| {
        request.url() == "https://apicert.sii.cl/recursos/v1/boleta.electronica.token"
    });

    Ok(())
}

#[laravel::test(app = production)]
async fn a_failed_receipt_upload_is_not_repeated(_app: Application) -> laravel::Result<()> {
    let envelope = envelope().await?;
    let cases = [
        (
            500,
            json!({}),
            "SII Upload request failed with status 500.",
            3,
        ),
        (
            200,
            json!({ "trackid": 0 }),
            "SII Upload response did not contain a valid TrackID.",
            3,
        ),
        (
            401,
            json!({}),
            "SII Upload rejected the authentication token (401).",
            6,
        ),
    ];

    for (status, body, message, requests) in cases {
        laravel::cache::flush().await?;
        let http =
            authenticating_rest().with("*envio", client::response().status(status).json(body));
        let failure = BoletaRestGateway
            .upload(&envelope, SIGNED)
            .await
            .unwrap_err();

        assert_eq!(failure.to_string(), message);
        http.assert_sent_count(requests);
    }

    Ok(())
}

#[laravel::test(app = production)]
async fn an_envelope_status_carries_the_wait_sii_asks(_app: Application) -> laravel::Result<()> {
    let mut envelope = envelope().await?;
    envelope.track_id = Some("12345".to_owned());
    let body = json!({ "trackid": 12345, "estado": "EPR" });
    let http = authenticating_rest().with(
        "*envio/*",
        client::sequence()
            .push(
                client::response()
                    .header("X-Retry-After", "30")
                    .json(body.clone()),
            )
            .push(body.clone())
            .push(401)
            .push(body.clone())
            .push(500),
    );

    let status = BoletaRestGateway.track_status(&envelope).await?;
    assert_eq!((status.status.as_str(), status.retry_after), ("EPR", 30));
    assert_eq!(status.raw, body);
    let request = http.sent().pop().unwrap();
    assert_eq!(
        request.url(),
        "https://api.sii.cl/recursos/v1/boleta.electronica.envio/76123456-0-12345"
    );
    assert_eq!(request.method().as_str(), "GET");
    assert!(request.has_header("cookie", &format!("TOKEN={TOKEN}")));

    let status = BoletaRestGateway.track_status(&envelope).await?;
    assert_eq!(status.retry_after, 10);
    // A 401 is answered by a new token and a second request.
    assert_eq!(
        BoletaRestGateway.track_status(&envelope).await?.status,
        "EPR"
    );
    let failure = BoletaRestGateway.track_status(&envelope).await.unwrap_err();
    assert_eq!(
        failure.to_string(),
        "SII Status Query failed with status 500."
    );

    Ok(())
}

#[laravel::test(app = production)]
async fn a_receipt_status_is_asked_as_the_openapi_says(_app: Application) -> laravel::Result<()> {
    let mut dte = dte().await?;
    dte.document_type = 39;
    dte.folio = Some(500);
    dte.issued_on = Some("2026-08-06".parse().unwrap());
    dte.amount_total = 1190;
    let http = authenticating_rest().with("*estado*", json!({ "codigo": "DOK" }));

    let status = BoletaRestGateway.document_status(&dte).await?;

    assert_eq!(status, json!({ "codigo": "DOK" }));
    assert_eq!(
        http.sent().pop().unwrap().url(),
        "https://api.sii.cl/recursos/v1/boleta.electronica/76123456-0-39-500/estado\
         ?rut_receptor=12345678&dv_receptor=5&monto=1190&fechaEmision=06-08-2026"
    );

    dte.receiver.num = 0;
    BoletaRestGateway.document_status(&dte).await?;
    assert!(
        http.sent()
            .pop()
            .unwrap()
            .url()
            .contains("rut_receptor=0&dv_receptor=0&")
    );

    for response in [401, 500] {
        let _http = authenticating_rest().with("*estado*", response);
        let failure = BoletaRestGateway.document_status(&dte).await.unwrap_err();
        assert!(failure.to_string().starts_with("SII Document Status Query"));
    }

    dte.folio = None;
    let failure = BoletaRestGateway.document_status(&dte).await.unwrap_err();
    assert!(matches!(
        failure.downcast_ref::<DteError>(),
        Some(DteError::SiiRequest(_))
    ));

    Ok(())
}
