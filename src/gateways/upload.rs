//! Upload of envelopes and books to the `DTEUpload` CGI.

use std::time::Duration;

use laracrust_rut::Rut;
use laravel::http::client::{self, Attachment};

use super::{connection_failed, environment, prepare, send_retrying, with_soap_token};
use crate::data::Token;
use crate::encoding::to_latin1;
use crate::error::DteError;
use crate::models::SiiDteEnvelope;

/// Path of the upload CGI; SII routes by the payload.
pub(super) const UPLOAD_PATH: &str = "/cgi_dte/UPL/DTEUpload";

/// Seconds before each repetition of an envelope upload that failed in transport or with a 5xx.
const UPLOAD_DELAYS: [u64; 5] = [1, 2, 3, 3, 3];

/// The `STATUS` with which the CGI says the request is not authenticated.
const NOT_AUTHENTICATED: &str = "5";

/// Uploads envelopes of documents (`EnvioDTE`).
pub struct UploadGateway;

impl UploadGateway {
    /// Uploads the signed XML of `envelope` as ISO-8859-1 bytes and returns the track id.
    ///
    /// Transport and 5xx failures are tried again; a rejected token is replaced once. In `local`
    /// and `testing` nothing is sent and the id is `fake-track-id-{id}`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] for a failed or unreadable response,
    /// [`DteError::UploadRejected`] when SII refuses the file, [`DteError::TokenInvalid`] when a
    /// second token is rejected, and the failures of authenticating.
    pub async fn upload(
        &self,
        envelope: &SiiDteEnvelope,
        signed_xml: &str,
    ) -> laravel::Result<String> {
        let Some(base) = environment().soap_base_url() else {
            return Ok(format!("fake-track-id-{}", envelope.id));
        };

        post_file(
            base,
            &envelope.issuer,
            &envelope.sender,
            signed_xml,
            "envio.xml",
            &UPLOAD_DELAYS,
        )
        .await
    }
}

/// Posts a signed file of `issuer`, sent by `sender`, and returns the track id.
///
/// # Errors
///
/// Returns what [`UploadGateway::upload`] returns.
pub(super) async fn post_file(
    base: &str,
    issuer: &Rut,
    sender: &Rut,
    signed_xml: &str,
    file_name: &str,
    delays: &[u64],
) -> laravel::Result<String> {
    let url = format!("{base}{UPLOAD_PATH}");
    let contents = to_latin1(signed_xml);
    let fields = [
        ("rutSender", sender.num.to_string()),
        ("dvSender", sender.vd.clone()),
        ("rutCompany", issuer.num.to_string()),
        ("dvCompany", issuer.vd.clone()),
    ];

    let (url, contents, fields) = (url.as_str(), &contents, &fields);

    with_soap_token(issuer, |token: Token| async move {
        let response = send_retrying(delays, || {
            prepare(client::post(url), Some(&token))
                .timeout(Duration::from_secs(60))
                .form(fields)
                .attach(
                    "archivo",
                    Attachment::from_data(contents.clone(), file_name).mime("text/xml"),
                )
        })
        .await
        .map_err(|error| connection_failed(&error))?;

        if response.status() == 401 {
            return Err(rejected_token().into());
        }

        if !response.successful() {
            return Err(failed_upload(response.status().as_u16()).into());
        }

        Ok(parse_track_id(&response.text())?)
    })
    .await
}

/// The error of a 401 on an upload.
pub(super) fn rejected_token() -> DteError {
    DteError::TokenInvalid("SII Upload rejected the authentication token (401).".to_owned())
}

/// The error of an upload answered with a failure status.
pub(super) fn failed_upload(status: u16) -> DteError {
    DteError::SiiRequest(format!("SII Upload request failed with status {status}."))
}

/// The error of an upload answer without a track id.
pub(super) fn missing_track_id() -> DteError {
    DteError::SiiRequest("SII Upload response did not contain a valid TrackID.".to_owned())
}

/// Reads the `TRACKID` of a `RECEPCIONDTE` answer.
///
/// # Errors
///
/// Returns [`DteError::TokenInvalid`] for status 5, [`DteError::UploadRejected`] for another
/// non-zero status and [`DteError::SiiRequest`] without either.
fn parse_track_id(body: &str) -> Result<String, DteError> {
    if let Some(id) = tag_text(body, "trackid")
        && id.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Ok(id.to_owned());
    }

    match tag_text(body, "status") {
        Some(NOT_AUTHENTICATED) => Err(DteError::TokenInvalid(
            "SII Upload rejected the authentication token (status 5).".to_owned(),
        )),
        Some(status) if status != "0" => Err(DteError::UploadRejected(status.to_owned())),
        _ => Err(missing_track_id()),
    }
}

/// Returns the non-empty text of the first `<name>text</name>`, ignoring the case of the name.
/// The answer is scanned, not parsed, because SII also answers with HTML.
fn tag_text<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    // ASCII lowercasing keeps every byte position, so indices found here fit `body`.
    let lower = body.to_ascii_lowercase();
    let start = lower.find(&format!("<{name}>"))? + name.len() + 2;
    let length = lower[start..].find('<')?;
    let end = start + length;

    (length > 0 && lower[end..].starts_with(&format!("</{name}>"))).then(|| &body[start..end])
}
