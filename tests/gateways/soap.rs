//! SOAP authentication and status queries.

use laracrust_dte::DteError;
use laracrust_dte::DteType;
use laracrust_dte::gateways::SoapGateway;
use laravel::Application;
use laravel::http::client;
use laravel::task;
use laravel::time::ToSpan;

use crate::support::*;

fn error(failure: laravel::Error) -> DteError {
    failure
        .downcast_ref::<DteError>()
        .cloned()
        .unwrap_or_else(|| panic!("not a package error: {failure}"))
}

fn envelope(operation: &str, parts: &[(&str, &str)]) -> String {
    let parts: String = parts
        .iter()
        .map(|(name, value)| format!("<{name} xsi:type=\"xsd:string\">{value}</{name}>"))
        .collect();
    let body = if parts.is_empty() {
        format!("<ns1:{operation} xmlns:ns1=\"http://DefaultNamespace\"/>")
    } else {
        format!("<ns1:{operation} xmlns:ns1=\"http://DefaultNamespace\">{parts}</ns1:{operation}>")
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <SOAP-ENV:Envelope xmlns:SOAP-ENV=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         SOAP-ENV:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <SOAP-ENV:Body>{body}</SOAP-ENV:Body></SOAP-ENV:Envelope>"
    )
}

#[laravel::test(app = production)]
async fn authentication_exchanges_a_signed_seed_for_a_token(
    _app: Application,
) -> laravel::Result<()> {
    let http = authenticating();

    assert_eq!(SoapGateway.authenticate(&issuer(), None).await?, TOKEN);

    let [first, second] = http.sent().try_into().unwrap();
    assert_eq!(first.url(), "https://palena.sii.cl/DTEWS/CrSeed.jws");
    assert_eq!(
        second.url(),
        "https://palena.sii.cl/DTEWS/GetTokenFromSeed.jws"
    );
    for request in [&first, &second] {
        assert_eq!(request.method().as_str(), "POST");
        assert!(request.has_header("soapaction", "\"\""));
        assert!(request.has_header("content-type", "text/xml; charset=utf-8"));
        assert!(request.has_header("user-agent", AGENT));
        assert!(request.header("cookie").is_none());
    }
    assert_eq!(
        String::from_utf8_lossy(first.body()),
        envelope("getSeed", &[])
    );

    // The signed seed is the golden SOAP form that PHP also produces, escaped as one string.
    let golden = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/golden/seed/soap/document.xml"
    ))?;
    let escaped = golden
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    assert_eq!(
        String::from_utf8_lossy(second.body()),
        envelope("getToken", &[("pszXml", &escaped)])
    );

    Ok(())
}

#[laravel::test(app = certification)]
async fn certification_authenticates_on_maullin(_app: Application) -> laravel::Result<()> {
    let http = authenticating();

    SoapGateway.authenticate(&issuer(), None).await?;

    http.assert_sent(|request| request.url() == "https://maullin.sii.cl/DTEWS/CrSeed.jws");

    Ok(())
}

#[laravel::test(app = production)]
async fn a_seed_that_was_not_generated_is_asked_once_more(
    _app: Application,
) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "*CrSeed.jws",
            client::sequence().push(seed("-1")).push(seed("00")),
        )
        .with("*GetTokenFromSeed.jws", token("00", TOKEN));

    assert_eq!(SoapGateway.authenticate(&issuer(), None).await?, TOKEN);
    http.assert_sent_count(3);

    let http = client::fake().with("*CrSeed.jws", seed("-1"));
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());

    assert_eq!(
        failure,
        DteError::SeedUnavailable("SII seed is unavailable after retry (state '-1').".to_owned())
    );
    http.assert_sent_count(2);

    Ok(())
}

#[laravel::test(app = production)]
async fn a_busy_seed_database_is_waited_for(_app: Application) -> laravel::Result<()> {
    let sleeps = task::fake_sleep();
    let http = client::fake().with("*CrSeed.jws", seed("-2"));

    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());

    assert_eq!(
        failure,
        DteError::SeedUnavailable("SII seed is unavailable after multiple retries.".to_owned())
    );
    http.assert_sent_count(5);
    assert_eq!(
        sleeps.slept(),
        [0.seconds(), 5.seconds(), 10.seconds(), 15.seconds()]
    );

    let http = client::fake()
        .with(
            "*CrSeed.jws",
            client::sequence().push(seed("-2")).push(seed("00")),
        )
        .with("*GetTokenFromSeed.jws", token("00", TOKEN));
    assert_eq!(SoapGateway.authenticate(&issuer(), None).await?, TOKEN);
    http.assert_sent_count(3);

    Ok(())
}

#[laravel::test(app = production)]
async fn a_pending_token_is_waited_for(_app: Application) -> laravel::Result<()> {
    let _sleeps = task::fake_sleep();
    let http = client::fake().with("*CrSeed.jws", seed("00")).with(
        "*GetTokenFromSeed.jws",
        client::sequence()
            .push(token("12", ""))
            .push(token("00", TOKEN)),
    );

    assert_eq!(SoapGateway.authenticate(&issuer(), None).await?, TOKEN);
    http.assert_sent_count(3);

    let http = client::fake()
        .with("*CrSeed.jws", seed("00"))
        .with("*GetTokenFromSeed.jws", token("12", ""));
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());

    assert_eq!(
        failure.to_string(),
        "SII could not exchange the seed for a token after multiple retries."
    );
    http.assert_sent_count(6);

    Ok(())
}

#[laravel::test(app = production)]
async fn every_refused_token_state_is_reported(_app: Application) -> laravel::Result<()> {
    for code in ["01", "02", "04", "05", "06", "11"] {
        let _http = client::fake()
            .with("*CrSeed.jws", seed("00"))
            .with("*GetTokenFromSeed.jws", token(code, ""));
        let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());

        assert!(matches!(failure, DteError::Authentication(_)), "{code}");
        assert!(failure.to_string().contains(&format!("(code {code})")));
    }

    let _http = client::fake()
        .with("*CrSeed.jws", seed("00"))
        .with("*GetTokenFromSeed.jws", token("-3", ""));
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(
        failure,
        DteError::Authentication(
            "SII rejected the certificate: it is invalid, expired or the RUT is not enrolled."
                .to_owned()
        )
    );

    let _http = client::fake()
        .with("*CrSeed.jws", seed("00"))
        .with("*GetTokenFromSeed.jws", token("99", ""));
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(
        failure.to_string(),
        "SII returned an unexpected token state '99'."
    );

    let _http = client::fake().with("*CrSeed.jws", seed("7"));
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(
        failure.to_string(),
        "SII returned an unexpected seed state '7'."
    );

    let _http = client::fake().with("*CrSeed.jws", soap("getSeed", "not xml"));
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(
        failure.to_string(),
        "Unable to parse the SII seed response."
    );

    let _http = client::fake().with("*CrSeed.jws", "<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>");
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert!(matches!(failure, DteError::InvalidXml(_)));

    Ok(())
}

#[laravel::test(app = without_certificate)]
async fn authentication_needs_a_certificate(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());

    assert_eq!(
        failure.to_string(),
        "No digital certificate resolved for issuer 76123456-0"
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = testing)]
async fn soap_refuses_to_run_outside_sii_environments(_app: Application) -> laravel::Result<()> {
    let http = client::fake();

    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(
        failure.to_string(),
        "Cannot authenticate because no SOAP Base URL is available in this environment."
    );
    let failure = error(
        SoapGateway
            .envelope_status(&issuer(), "1")
            .await
            .unwrap_err(),
    );
    assert_eq!(
        failure.to_string(),
        "Cannot resolve the WSDL URL without a SOAP base URL."
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = production)]
async fn a_status_query_sends_the_token_in_the_cookie(_app: Application) -> laravel::Result<()> {
    let result = answer("EPR", "GLOSA", "ok");
    let http = authenticating().with("*QueryEstUp.jws", soap("getEstUp", &result));

    assert_eq!(SoapGateway.envelope_status(&issuer(), "987").await?, result);

    let request = http.sent().pop().unwrap();
    assert_eq!(request.url(), "https://palena.sii.cl/DTEWS/QueryEstUp.jws");
    assert!(request.has_header("cookie", &format!("TOKEN={TOKEN}")));
    assert!(request.has_header("user-agent", AGENT));
    assert!(request.has_header("soapaction", "\"\""));
    assert_eq!(
        String::from_utf8_lossy(request.body()),
        envelope(
            "getEstUp",
            &[
                ("RutCompania", "76123456"),
                ("DvCompania", "0"),
                ("TrackId", "987"),
                ("Token", TOKEN),
            ]
        )
    );

    // The second query reuses the cached token.
    SoapGateway.envelope_status(&issuer(), "987").await?;
    http.assert_sent_count(4);

    Ok(())
}

#[laravel::test(app = production)]
async fn a_document_query_sends_every_part_in_order(_app: Application) -> laravel::Result<()> {
    let http = authenticating()
        .with(
            "*QueryEstDte.jws",
            soap("getEstDte", &answer("DOK", "A", "b")),
        )
        .with(
            "*QueryEstDteAv.jws",
            soap("getEstDteAv", &answer("00", "A", "b")),
        );
    let dte = dte().await?;

    SoapGateway.document_status(&dte).await?;
    let request = http.sent().pop().unwrap();
    assert_eq!(request.url(), "https://palena.sii.cl/DTEWS/QueryEstDte.jws");
    assert_eq!(
        String::from_utf8_lossy(request.body()),
        envelope(
            "getEstDte",
            &[
                ("RutConsultante", "76123456"),
                ("DvConsultante", "0"),
                ("RutCompania", "76123456"),
                ("DvCompania", "0"),
                ("RutReceptor", "12345678"),
                ("DvReceptor", "5"),
                ("TipoDte", "33"),
                ("FolioDte", "501"),
                ("FechaEmisionDte", "06082026"),
                ("MontoDte", "119000"),
                ("Token", TOKEN),
            ]
        )
    );

    SoapGateway
        .advanced_status(
            &dte.issuer,
            &dte.receiver,
            DteType::from_code(33).unwrap(),
            501,
            dte.issued_on.unwrap(),
            119_000,
        )
        .await?;
    let request = http.sent().pop().unwrap();
    assert_eq!(
        request.url(),
        "https://palena.sii.cl/DTEWS/QueryEstDteAv.jws"
    );
    assert_eq!(
        String::from_utf8_lossy(request.body()),
        envelope(
            "getEstDteAv",
            &[
                ("RutEmisor", "76123456"),
                ("DvEmisor", "0"),
                ("RutReceptor", "12345678"),
                ("DvReceptor", "5"),
                ("TipoDoc", "33"),
                ("Folio", "501"),
                ("FchEmis", "06-08-2026"),
                ("MontoTotal", "119000"),
                ("Token", TOKEN),
            ]
        )
    );

    Ok(())
}

#[laravel::test(app = production)]
async fn an_invalid_token_is_replaced_once(_app: Application) -> laravel::Result<()> {
    for code in ["001", "002", "003"] {
        laravel::cache::flush().await?;
        let http = authenticating().with(
            "*QueryEstUp.jws",
            client::sequence()
                .push(soap("getEstUp", &answer(code, "A", "b")))
                .push(soap("getEstUp", &answer("EPR", "A", "b"))),
        );

        let result = SoapGateway.envelope_status(&issuer(), "1").await?;

        assert!(result.contains("EPR"));
        // Seed and token twice, two queries.
        http.assert_sent_count(6);
    }

    laravel::cache::flush().await?;
    let http = authenticating().with(
        "*QueryEstUp.jws",
        soap("getEstUp", &answer("001", "A", "b")),
    );
    let failure = error(
        SoapGateway
            .envelope_status(&issuer(), "1")
            .await
            .unwrap_err(),
    );

    assert_eq!(
        failure,
        DteError::TokenInvalid("SII SOAP token was invalidated (001/002/003).".to_owned())
    );
    http.assert_sent_count(6);

    Ok(())
}

#[laravel::test(app = production)]
async fn only_transport_and_server_failures_are_retried(_app: Application) -> laravel::Result<()> {
    let sleeps = task::fake_sleep();
    let http = client::fake()
        .with(
            "*CrSeed.jws",
            client::sequence()
                .push(client::failed_connection())
                .push(503)
                .push(seed("00")),
        )
        .with("*GetTokenFromSeed.jws", token("00", TOKEN));

    SoapGateway.authenticate(&issuer(), None).await?;
    http.assert_sent_count(4);
    assert_eq!(sleeps.slept(), [1.seconds(), 2.seconds()]);

    let http = client::fake().with("*CrSeed.jws", 500);
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(
        failure.to_string(),
        "SII getSeed request failed with status 500."
    );
    http.assert_sent_count(6);

    let http = client::fake().with("*CrSeed.jws", client::failed_connection());
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert_eq!(failure.to_string(), "SII connection failed");
    http.assert_sent_count(6);

    let http = client::fake().with("*CrSeed.jws", 403);
    let failure = error(SoapGateway.authenticate(&issuer(), None).await.unwrap_err());
    assert!(matches!(failure, DteError::SiiRequest(_)));
    http.assert_sent_count(1);

    Ok(())
}
