//! SII faked in certification, and the signed envelope of the ground truth.

#![allow(dead_code)] // Each test target uses only some helpers.

use laracrust_dte::encoding::from_latin1;
use laracrust_dte::models::{SiiInboundDocument, SiiInterchangeLog};
use laracrust_dte::{CompanyData, DteConfig, InboundDteStatus, InboundEmailData};
use laravel::Application;
use laravel::http::client::{self, HttpFake};
use laravel::model::create;
use laravel::storage;

const PFX: &[u8] = include_bytes!("../fixtures/static/user_password_is_password.pfx");
const ENVELOPE: &[u8] = include_bytes!("../fixtures/ground_truth_envelope_set.xml");

/// Certification, so that SOAP runs against the fake.
pub fn certification() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(CompanyData::new(crate::common::issuer()));
        })
        .refresh_database()
        .create()
}

/// [`certification`] for the company the envelope of the ground truth is sent to.
pub fn recipient() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
            let mut issuer = crate::common::issuer();
            issuer.rut = crate::common::rut("60803000-K");
            dte.company = Some(CompanyData::new(issuer));
        })
        .refresh_database()
        .create()
}

/// Eight signed documents sent to 60803000-K.
pub fn envelope() -> String {
    from_latin1(ENVELOPE)
}

pub fn email(message_id: &str, xml: &str) -> InboundEmailData {
    InboundEmailData::new(message_id, "dte@vendor.cl", "Envio", xml)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn soap(operation: &str, body: &str) -> String {
    let result = format!(
        "<SII:RESPUESTA xmlns:SII=\"http://www.sii.cl/XMLSchema\"><SII:RESP_BODY>{body}\
         </SII:RESP_BODY></SII:RESPUESTA>"
    );

    format!(
        "<?xml version=\"1.0\"?><e xmlns:ns1=\"http://DefaultNamespace\"><ns1:{operation}Response>\
         <{operation}Return>{}</{operation}Return></ns1:{operation}Response></e>",
        escape(&result)
    )
}

/// Fakes authentication, the document query (`query` is the response body) and the claim
/// registry answering `claim` (`0` is success), and puts the certificate on the disk.
pub async fn sii(query: &str, claim: u8) -> laravel::Result<HttpFake> {
    storage::fake("local")?
        .put("dte/certificate.p12", PFX)
        .await?;

    Ok(client::fake()
        .with(
            "*CrSeed.jws",
            soap("getSeed", "<ESTADO>00</ESTADO><SEMILLA>1</SEMILLA>"),
        )
        .with(
            "*GetTokenFromSeed.jws",
            soap("getToken", "<ESTADO>00</ESTADO><TOKEN>secret-token</TOKEN>"),
        )
        .with("*QueryEstDteAv.jws", soap("getEstDteAv", query))
        .with(
            "*registroreclamodte*",
            format!("<e><return><codResp>{claim}</codResp></return></e>"),
        ))
}

/// A stored invoice, folio 1, that came in an email.
pub async fn received(status: InboundDteStatus) -> laravel::Result<SiiInboundDocument> {
    let log = create!(SiiInterchangeLog {
        message_id: Some("m-1".to_owned()),
        direction: "in",
        kind: "email",
        sender: "dte@vendor.cl",
        recipient: "76123456-0",
    })
    .await?;

    create!(SiiInboundDocument {
        sii_interchange_log_id: Some(log.id),
        issuer: crate::common::rut("11111111-1"),
        receiver: crate::common::rut("76123456-0"),
        document_type: 33_u8,
        folio: 1_u32,
        issued_on: "2026-01-05".parse::<laravel::time::civil::Date>()?,
        amount_total: 11_900_i64,
        status,
        received_at: Some(laravel::now().timestamp()),
    })
    .await
}
