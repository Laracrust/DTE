//! The REST API of electronic receipts (boletas): authentication, upload and status.

use std::time::Duration;

use laracrust_rut::Rut;
use laravel::http::client::{self, Attachment, Response};
use serde_json::{Value, json};

use super::soap::{signed_seed, stamped};
use super::upload::{failed_upload, missing_track_id, rejected_token};
use super::{certificate_of, connection_failed, environment, prepare, with_rest_token};
use crate::data::{Token, TrackStatus};
use crate::encoding::to_latin1;
use crate::error::DteError;
use crate::models::{SiiDte, SiiDteEnvelope};
use crate::xml::XmlDocument;

/// The token answered where SII is not contacted.
const FAKE_TOKEN: &str = "fake-token";

/// Seconds to wait before the next poll when SII does not say.
const DEFAULT_RETRY_AFTER: u64 = 10;

/// Exchanges a signed seed for a REST token.
pub struct RestAuthGateway;

impl RestAuthGateway {
    /// Obtains a new token of `issuer`, without reading or writing the cache.
    ///
    /// `base_url` replaces the address of the environment. In `local` and `testing` the token is
    /// `fake-token`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SeedUnavailable`] without a readable seed,
    /// [`DteError::Certificate`] without a certificate and [`DteError::Authentication`] without a
    /// readable token.
    pub async fn fetch_token(
        &self,
        issuer: &Rut,
        base_url: Option<&str>,
    ) -> laravel::Result<String> {
        let Some(base) = base_url.or_else(|| environment().rest_base_url()) else {
            return Ok(FAKE_TOKEN.to_owned());
        };

        let seed_failed = || DteError::SeedUnavailable("Failed to get seed from SII.".to_owned());
        let response = prepare(
            client::get(format!("{base}/boleta.electronica.semilla")),
            None,
        )
        .await
        .map_err(|_| seed_failed())?;

        if !response.successful() {
            return Err(seed_failed().into());
        }

        let seed = first_text(&response, "SEMILLA").ok_or_else(|| {
            DteError::SeedUnavailable("Invalid seed response from SII.".to_owned())
        })?;
        let signed = signed_seed(&seed, &certificate_of(issuer).await?)?;

        let token_failed = || DteError::Authentication("Failed to get token from SII.".to_owned());
        let response = prepare(
            client::post(format!("{base}/boleta.electronica.token")),
            None,
        )
        .body(signed.into_bytes(), "application/xml")
        .await
        .map_err(|_| token_failed())?;

        if !response.successful() {
            return Err(token_failed().into());
        }

        first_text(&response, "TOKEN").ok_or_else(|| {
            DteError::Authentication("Invalid token response from SII.".to_owned()).into()
        })
    }
}

/// Uploads envelopes of receipts and asks how they and their receipts went.
///
/// Calls run with the cached REST token, replaced once when SII rejects it.
pub struct BoletaRestGateway;

impl BoletaRestGateway {
    /// Uploads the signed XML of `envelope` as ISO-8859-1 bytes and returns the track id.
    ///
    /// In `local` and `testing` nothing is sent and the id is `fake-track-id-{id}`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] for a failed response or one without track id,
    /// [`DteError::TokenInvalid`] when a second token is rejected, and the failures of
    /// authenticating.
    pub async fn upload(
        &self,
        envelope: &SiiDteEnvelope,
        signed_xml: &str,
    ) -> laravel::Result<String> {
        let Some(base) = environment().rest_upload_base_url() else {
            return Ok(format!("fake-track-id-{}", envelope.id));
        };

        let url = format!("{base}/boleta.electronica.envio");
        let contents = to_latin1(signed_xml);
        let fields = [
            ("rutSender", envelope.sender.num.to_string()),
            ("dvSender", envelope.sender.vd.clone()),
            ("rutCompany", envelope.issuer.num.to_string()),
            ("dvCompany", envelope.issuer.vd.clone()),
        ];

        let (url, contents, fields) = (url.as_str(), &contents, &fields);

        with_rest_token(&envelope.issuer, |token: Token| async move {
            let response = prepare(client::post(url), Some(&token))
                .timeout(Duration::from_secs(60))
                .form(fields)
                .attach(
                    "archivo",
                    Attachment::from_data(contents.clone(), "envio.xml").mime("application/xml"),
                )
                .await
                .map_err(|error| connection_failed(&error))?;

            if response.status() == 401 {
                return Err(rejected_token().into());
            }

            if !response.successful() {
                return Err(failed_upload(response.status().as_u16()).into());
            }

            let answer = response.json::<Value>().unwrap_or_default();
            let track_id = match &answer["trackid"] {
                Value::Number(number) => number
                    .as_u64()
                    .filter(|&id| id > 0)
                    .map(|id| id.to_string()),
                Value::String(text) => Some(text.clone()).filter(|text| !text.is_empty()),
                _ => None,
            };

            Ok(track_id.ok_or_else(missing_track_id)?)
        })
        .await
    }

    /// Asks for the status of an uploaded envelope, with the wait SII requires before asking
    /// again (`X-Retry-After`, 10 seconds without it).
    ///
    /// In `local` and `testing` the status is a fake `REC`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] for an envelope without track id or a failed response,
    /// [`DteError::TokenInvalid`] when a second token is rejected, and the failures of
    /// authenticating.
    pub async fn track_status(&self, envelope: &SiiDteEnvelope) -> laravel::Result<TrackStatus> {
        let Some(base) = environment().rest_base_url() else {
            return Ok(TrackStatus::from_response(fake_status()));
        };

        let track_id = envelope.track_id.as_deref().ok_or_else(|| {
            DteError::SiiRequest("The envelope has no track id to query.".to_owned())
        })?;
        let url = format!(
            "{base}/boleta.electronica.envio/{}-{}-{track_id}",
            envelope.issuer.num, envelope.issuer.vd
        );

        let url = url.as_str();

        with_rest_token(&envelope.issuer, |token: Token| async move {
            let response = prepare(client::get(url), Some(&token))
                .await
                .map_err(|error| connection_failed(&error))?;

            check_status(&response, "Status Query")?;

            let retry_after = response
                .header("x-retry-after")
                .and_then(|seconds| seconds.trim().parse().ok())
                .unwrap_or(DEFAULT_RETRY_AFTER);

            Ok(
                TrackStatus::from_response(response.json().unwrap_or_else(|_| json!({})))
                    .retry_after(retry_after),
            )
        })
        .await
    }

    /// Asks for the status of one receipt and returns SII's JSON answer.
    ///
    /// In `local` and `testing` the answer is a fake `REC`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] for a receipt without folio or issue date, and the
    /// failures of [`track_status`](Self::track_status).
    pub async fn document_status(&self, dte: &SiiDte) -> laravel::Result<Value> {
        let Some(base) = environment().rest_base_url() else {
            return Ok(fake_status());
        };

        let (folio, issued_on) = stamped(dte)?;
        let url = format!(
            "{base}/boleta.electronica/{}-{}-{}-{folio}/estado",
            dte.issuer.num, dte.issuer.vd, dte.document_type
        );
        // A receipt to nobody in particular has no receiver number.
        let (number, digit) = match dte.receiver.num {
            0 => (0, "0"),
            number => (number, dte.receiver.vd.as_str()),
        };
        let parameters = [
            ("rut_receptor", number.to_string()),
            ("dv_receptor", digit.to_owned()),
            ("monto", dte.amount_total.to_string()),
            ("fechaEmision", issued_on.strftime("%d-%m-%Y").to_string()),
        ];

        let (url, parameters) = (url.as_str(), &parameters);

        with_rest_token(&dte.issuer, |token: Token| async move {
            let response = prepare(client::get(url), Some(&token))
                .query(parameters)
                .await
                .map_err(|error| connection_failed(&error))?;

            check_status(&response, "Document Status Query")?;

            Ok(response.json().unwrap_or_else(|_| json!({})))
        })
        .await
    }
}

/// The answer of a status query where SII is not contacted.
fn fake_status() -> Value {
    json!({ "estado": "REC", "glosa": "Faked status" })
}

/// Fails a query answered with 401 or another failure status.
///
/// # Errors
///
/// Returns [`DteError::TokenInvalid`] or [`DteError::SiiRequest`].
fn check_status(response: &Response, query: &str) -> Result<(), DteError> {
    if response.status() == 401 {
        return Err(DteError::TokenInvalid(format!(
            "SII {query} rejected the authentication token (401)."
        )));
    }

    if !response.successful() {
        return Err(DteError::SiiRequest(format!(
            "SII {query} failed with status {}.",
            response.status().as_u16()
        )));
    }

    Ok(())
}

/// Returns the non-empty text of the first element `name` of an XML answer, parsed with DTDs
/// forbidden.
fn first_text(response: &Response, name: &str) -> Option<String> {
    let document = XmlDocument::parse_bytes(response.bytes()).ok()?;
    let node = *document.find_by_name(name).first()?;
    let text = document.text(node).trim().to_owned();

    (!text.is_empty()).then_some(text)
}
