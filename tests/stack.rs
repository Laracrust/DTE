//! A debug build compiles and sends a document on half of the 2 MiB a tokio worker gets.

#[path = "common/mod.rs"]
mod common;
#[path = "common/documents.rs"]
mod documents;

use laracrust_dte::{CompanyData, DteConfig, DteStatus, EnvelopeStatus, Item, ReceiverData, Rut};
use laravel::http::client;
use laravel::testing::__run;

use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::models::SiiDte;

/// Half of the default tokio worker stack, leaving the other half to the application.
const STACK: usize = 1024 * 1024;

fn invoice() -> InvoiceBuilder {
    InvoiceBuilder::new()
        .received_by(
            ReceiverData::new(Rut::from_num(76_000_000), "Cliente S.A.")
                .activity("Comercio")
                .address("Uno 1")
                .commune("Santiago"),
        )
        .add_item(Item::new("Crema", 1_000))
}

#[test]
fn a_full_send_fits_in_half_a_worker_stack() {
    let app = common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(
                CompanyData::new(documents::golden_issuer()).sender_rut(Rut::from_num(12_345_678)),
            );
        })
        .refresh_database()
        .create();

    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || __run(app.scope(async || send(&app).await.unwrap())))
        .unwrap()
        .join()
        .unwrap();
}

async fn send(app: &laravel::Application) -> laravel::Result<()> {
    documents::prepare(app).await?;
    let soap = |operation: &str, name: &str| {
        let result = format!(
            "&lt;SII:RESPUESTA xmlns:SII=&quot;http://www.sii.cl/XMLSchema&quot;&gt;\
             &lt;SII:RESP_BODY&gt;&lt;ESTADO&gt;00&lt;/ESTADO&gt;&lt;{name}&gt;1&lt;/{name}&gt;\
             &lt;/SII:RESP_BODY&gt;&lt;/SII:RESPUESTA&gt;"
        );
        format!(
            "<Envelope><Body><{operation}Response><{operation}Return>{result}\
             </{operation}Return></{operation}Response></Body></Envelope>"
        )
    };
    let _http = client::fake()
        .with("*CrSeed.jws", soap("getSeed", "SEMILLA"))
        .with("*GetTokenFromSeed.jws", soap("getToken", "TOKEN"))
        .with(
            "*DTEUpload*",
            "<RECEPCIONDTE><STATUS>0</STATUS><TRACKID>7</TRACKID></RECEPCIONDTE>",
        );

    let envelope = invoice().send_sync().await?;
    assert_eq!(envelope.status, EnvelopeStatus::Uploaded);
    assert_eq!(envelope.track_id.as_deref(), Some("7"));

    let built: SiiDte = invoice().build_sync().await?;
    assert_eq!(built.status, DteStatus::Outbox);

    Ok(())
}
