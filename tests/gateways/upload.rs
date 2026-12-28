//! Envelope and book uploads to the CGI, and book statuses.

use std::sync::{Arc, Mutex};

use laracrust_dte::DteError;
use laracrust_dte::gateways::{IecvGateway, UploadGateway};
use laracrust_dte::models::SiiDteEnvelope;
use laravel::Application;
use laravel::http::client::{self, Request};
use laravel::task;
use laravel::time::ToSpan;
use tracing::instrument::WithSubscriber;

use crate::support::*;

const URL: &str = "https://palena.sii.cl/cgi_dte/UPL/DTEUpload";
const SIGNED: &str = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<A>Ni\u{f1}o</A>";
const RECEIVED: &str = "<RECEPCIONDTE><STATUS>0</STATUS><TRACKID>987654</TRACKID></RECEPCIONDTE>";

fn assert_upload(request: &Request, file_name: &str) {
    assert_eq!(request.url(), URL);
    assert_eq!(request.method().as_str(), "POST");
    assert!(request.has_header("cookie", &format!("TOKEN={TOKEN}")));
    assert!(request.has_header("user-agent", AGENT));
    let fields = request.data();
    assert_eq!(fields["rutSender"], "12345678");
    assert_eq!(fields["dvSender"], "5");
    assert_eq!(fields["rutCompany"], "76123456");
    assert_eq!(fields["dvCompany"], "0");
    let [file] = request.files() else {
        panic!("one file")
    };
    assert_eq!(file.name(), "archivo");
    assert_eq!(file.file_name(), file_name);
    assert_eq!(file.content_type(), "text/xml");
    assert_eq!(
        file.contents(),
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<A>Ni\xf1o</A>"
    );
}

async fn upload_error(envelope: &SiiDteEnvelope) -> String {
    let failure = UploadGateway.upload(envelope, SIGNED).await.unwrap_err();

    failure.to_string()
}

#[laravel::test(app = production)]
async fn an_envelope_is_posted_as_latin1(_app: Application) -> laravel::Result<()> {
    let http = authenticating().with("*DTEUpload", RECEIVED);

    let track = UploadGateway.upload(&envelope().await?, SIGNED).await?;

    assert_eq!(track, "987654");
    assert_upload(&http.sent().pop().unwrap(), "envio.xml");

    Ok(())
}

#[laravel::test(app = production)]
async fn a_rejected_upload_names_the_reason(_app: Application) -> laravel::Result<()> {
    let envelope = envelope().await?;

    let cases = [
        (
            "<STATUS>ERROR: invalid structure</STATUS>",
            "SII Upload rejected the envelope: ERROR: invalid structure",
        ),
        ("<STATUS>7</STATUS>", "SII Upload rejected the envelope: 7"),
        (
            "<STATUS>0</STATUS>",
            "SII Upload response did not contain a valid TrackID.",
        ),
        (
            "<html>\u{f1}</html>",
            "SII Upload response did not contain a valid TrackID.",
        ),
    ];

    for (body, message) in cases {
        let _http = authenticating().with("*DTEUpload", body);
        assert_eq!(upload_error(&envelope).await, message);
        assert!(!upload_error(&envelope).await.contains(TOKEN));
    }

    let http = authenticating().with("*DTEUpload", 403);
    assert_eq!(
        upload_error(&envelope).await,
        "SII Upload request failed with status 403."
    );
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test(app = production)]
async fn a_rejected_token_is_replaced_once(_app: Application) -> laravel::Result<()> {
    let envelope = envelope().await?;

    for rejected in [
        client::response().status(401),
        client::response().body("<STATUS>5</STATUS>"),
    ] {
        laravel::cache::flush().await?;
        let http = authenticating().with(
            "*DTEUpload",
            client::sequence().push(rejected).push(RECEIVED),
        );

        assert_eq!(UploadGateway.upload(&envelope, SIGNED).await?, "987654");
        http.assert_sent_count(6);
    }

    laravel::cache::flush().await?;
    let http = authenticating().with("*DTEUpload", 401);
    let failure = UploadGateway.upload(&envelope, SIGNED).await.unwrap_err();

    assert_eq!(
        failure.downcast_ref::<DteError>(),
        Some(&DteError::TokenInvalid(
            "SII Upload rejected the authentication token (401).".to_owned()
        ))
    );
    http.assert_sent_count(6);

    Ok(())
}

#[laravel::test(app = production)]
async fn server_and_transport_failures_of_an_upload_are_retried(
    _app: Application,
) -> laravel::Result<()> {
    let envelope = envelope().await?;
    let sleeps = task::fake_sleep();

    let http = authenticating().with("*DTEUpload", 500);
    assert_eq!(
        upload_error(&envelope).await,
        "SII Upload request failed with status 500."
    );
    http.assert_sent_count(2 + 6);
    assert_eq!(
        sleeps.slept(),
        [
            1.seconds(),
            2.seconds(),
            3.seconds(),
            3.seconds(),
            3.seconds()
        ]
    );

    let _http = authenticating().with("*DTEUpload", client::failed_connection());
    assert_eq!(upload_error(&envelope).await, "SII connection failed");

    Ok(())
}

#[laravel::test(app = testing)]
async fn uploads_are_faked_outside_sii_environments(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let envelope = envelope().await?;

    assert_eq!(
        UploadGateway.upload(&envelope, SIGNED).await?,
        format!("fake-track-id-{}", envelope.id)
    );
    let track = IecvGateway
        .upload(&envelope.issuer, &envelope.sender, SIGNED)
        .await?;
    assert!(track.starts_with("fake-iecv-track-id-"));

    let status = IecvGateway.status(&book().await?).await?;
    assert_eq!(status.send_state, "EPR");
    assert_eq!(status.book_state.as_deref(), Some("CTR"));
    assert_eq!(status.track_id, Some(1));
    assert_eq!(status.raw, "<fake-iecv-status/>");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = production)]
async fn a_book_is_posted_once(_app: Application) -> laravel::Result<()> {
    let envelope = envelope().await?;
    let http = authenticating().with("*DTEUpload", RECEIVED);

    let track = IecvGateway
        .upload(&envelope.issuer, &envelope.sender, SIGNED)
        .await?;

    assert_eq!(track, "987654");
    assert_upload(&http.sent().pop().unwrap(), "iecv.xml");

    laravel::cache::flush().await?;
    let http = authenticating().with("*DTEUpload", 500);
    let failure = IecvGateway
        .upload(&envelope.issuer, &envelope.sender, SIGNED)
        .await
        .unwrap_err();
    assert_eq!(
        failure.to_string(),
        "SII Upload request failed with status 500."
    );
    http.assert_sent_count(3);

    Ok(())
}

#[laravel::test(app = production)]
async fn a_book_status_is_read_by_local_name(_app: Application) -> laravel::Result<()> {
    let namespaced = "<SII:RESPUESTA xmlns:SII=\"http://www.sii.cl/XMLSchema\"><SII:RESP_BODY>\
        <SII:EstadoEnvio>EPR</SII:EstadoEnvio><SII:EstadoLibro>CTR</SII:EstadoLibro>\
        <SII:TrackId>123456</SII:TrackId><SII:DetErrEnvio>Error 1</SII:DetErrEnvio>\
        <SII:DetErrEnvio> </SII:DetErrEnvio><SII:DetErrEnvio>Error 2</SII:DetErrEnvio>\
        </SII:RESP_BODY></SII:RESPUESTA>";
    let _http = authenticating().with("*QueryEstUp.jws", soap("getEstUp", namespaced));

    let status = IecvGateway.status(&book().await?).await?;

    assert_eq!(status.send_state, "EPR");
    assert_eq!(status.book_state.as_deref(), Some("CTR"));
    assert_eq!(status.track_id, Some(123_456));
    assert_eq!(status.errors, ["Error 1", "Error 2"]);
    assert_eq!(status.raw, namespaced);

    let cases = [
        (
            "",
            "SII returned an empty response for the book status query.",
        ),
        (
            "<A/>",
            "The SII book status response did not contain an EstadoEnvio element.",
        ),
    ];
    for (result, message) in cases {
        let _http = authenticating().with("*QueryEstUp.jws", soap("getEstUp", result));
        let failure = IecvGateway.status(&book().await?).await.unwrap_err();
        assert_eq!(failure.to_string(), message);
    }

    Ok(())
}

/// Collects every log event as text.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<String>>);

impl tracing::field::Visit for Logs {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let line = format!("{}={value:?}\n", field.name());
        self.0.lock().unwrap().push_str(&line);
    }
}

impl tracing::Subscriber for Logs {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

#[laravel::test(app = production)]
async fn no_log_or_error_carries_the_token(_app: Application) -> laravel::Result<()> {
    let logs = Logs::default();
    let _sleeps = task::fake_sleep();
    let envelope = envelope().await?;

    for response in [
        client::sequence().when_empty(500),
        client::sequence().when_empty(401),
        client::sequence().when_empty(client::failed_connection()),
    ] {
        laravel::cache::flush().await?;
        let _http = authenticating().with("*DTEUpload", response);
        let failure = UploadGateway
            .upload(&envelope, SIGNED)
            .with_subscriber(logs.clone())
            .await
            .unwrap_err();
        assert!(!format!("{failure} {failure:?}").contains(TOKEN));
    }

    let logs = logs.0.lock().unwrap();
    assert!(
        logs.contains("SII connection failed"),
        "nothing was captured"
    );
    assert!(!logs.contains(TOKEN));

    Ok(())
}
