//! The SOAP services of SII (`/DTEWS/*.jws`): authentication and status queries.
//!
//! No WSDL is read at run time; the operations and the order of their parts are written here.

use std::time::Duration;

use laracrust_rut::Rut;
use laravel::http::client;
use laravel::task;
use laravel::time::civil::Date;

use super::{
    INVALID_TOKEN_CODES, certificate_of, connection_failed, environment, prepare, send_retrying,
    with_soap_token,
};
use crate::certificate::DigitalCertificate;
use crate::data::Token;
use crate::enums::{DteType, SiiAuthState};
use crate::error::DteError;
use crate::models::SiiDte;
use crate::xml::{XmlDocument, XmlWriter, sign_root};

/// Namespace of the `.jws` services.
const NAMESPACE: &str = "http://DefaultNamespace";

/// Seconds before each repetition of a SOAP call that failed in transport or with a 5xx.
const TRANSPORT_DELAYS: [u64; 5] = [1, 2, 3, 4, 5];

/// Seconds before each repetition when SII asks to come back later.
const BUSY_DELAYS: [u64; 4] = [0, 5, 10, 15];

/// The SOAP services of SII: seed and token exchange, and the status queries.
///
/// The queries run with the token of the bound
/// [`TokenProvider`](crate::contracts::TokenProvider), authenticating once more when SII rejects
/// it, and return the XML document SII embeds in its answer.
pub struct SoapGateway;

impl SoapGateway {
    /// Exchanges a signed seed for a new token, without reading or writing the cache.
    ///
    /// Waits and asks again, as SII requests, when the seed database fails or the token is still
    /// pending. `base_url` replaces the address of the environment.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NoSiiEndpoint`] in `local` and `testing`, [`DteError::Certificate`]
    /// without a certificate, [`DteError::SeedUnavailable`] when no seed is handed out,
    /// [`DteError::Authentication`] when SII refuses the certificate or the request, and
    /// [`DteError::SiiRequest`] for a failed or unreadable response.
    pub async fn authenticate(
        &self,
        issuer: &Rut,
        base_url: Option<&str>,
    ) -> laravel::Result<String> {
        let base = base_url
            .or_else(|| environment().soap_base_url())
            .ok_or_else(|| {
                DteError::NoSiiEndpoint(
                    "Cannot authenticate because no SOAP Base URL is available in this environment."
                        .to_owned(),
                )
            })?;
        let certificate = certificate_of(issuer).await?;
        let seed = fetch_seed(base).await?;

        exchange_seed(base, &signed_seed(&seed, &certificate)?).await
    }

    /// Asks `QueryEstUp.getEstUp` how the upload `track_id` of `issuer` went.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NoSiiEndpoint`] in `local` and `testing`, [`DteError::TokenInvalid`]
    /// when SII rejects a second token, and the failures of authenticating and of the call.
    pub async fn envelope_status(&self, issuer: &Rut, track_id: &str) -> laravel::Result<String> {
        let number = issuer.num.to_string();

        query(
            issuer,
            "QueryEstUp",
            "getEstUp",
            &[
                ("RutCompania", &number),
                ("DvCompania", &issuer.vd),
                ("TrackId", track_id),
            ],
        )
        .await
    }

    /// Asks `QueryEstDte.getEstDte` about one document, consulting as its issuer.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] for a document without folio or issue date, and what
    /// [`envelope_status`](Self::envelope_status) returns.
    pub async fn document_status(&self, dte: &SiiDte) -> laravel::Result<String> {
        let (folio, issued_on) = stamped(dte)?;

        document_query(
            &dte.issuer,
            &dte.issuer,
            &dte.receiver,
            &dte.document_type.to_string(),
            folio,
            issued_on,
            dte.amount_total,
        )
        .await
    }

    /// Asks `QueryEstDte.getEstDte` about a document `receiver` was sent, consulting as that
    /// receiver.
    ///
    /// # Errors
    ///
    /// Returns what [`envelope_status`](Self::envelope_status) returns.
    pub async fn received_status(
        &self,
        issuer: &Rut,
        receiver: &Rut,
        kind: DteType,
        folio: u32,
        issued_on: Date,
        amount_total: i64,
    ) -> laravel::Result<String> {
        document_query(
            receiver,
            issuer,
            receiver,
            &kind.code().to_string(),
            folio,
            issued_on,
            amount_total,
        )
        .await
    }

    /// The old name of [`received_status`](Self::received_status). SII reserves its advanced
    /// query to who represents the issuer, so this no longer calls it.
    ///
    /// # Errors
    ///
    /// Returns what [`envelope_status`](Self::envelope_status) returns.
    #[deprecated(since = "0.1.1", note = "use `received_status`")]
    pub async fn advanced_status(
        &self,
        issuer: &Rut,
        receiver: &Rut,
        kind: DteType,
        folio: u32,
        issued_on: Date,
        amount_total: i64,
    ) -> laravel::Result<String> {
        self.received_status(issuer, receiver, kind, folio, issued_on, amount_total)
            .await
    }
}

/// Runs `QueryEstDte.getEstDte` with the token of `consultant`.
///
/// # Errors
///
/// Returns what [`query`] returns.
async fn document_query(
    consultant: &Rut,
    issuer: &Rut,
    receiver: &Rut,
    kind: &str,
    folio: u32,
    issued_on: Date,
    amount_total: i64,
) -> laravel::Result<String> {
    query(
        consultant,
        "QueryEstDte",
        "getEstDte",
        &[
            ("RutConsultante", &consultant.num.to_string()),
            ("DvConsultante", &consultant.vd),
            ("RutCompania", &issuer.num.to_string()),
            ("DvCompania", &issuer.vd),
            ("RutReceptor", &receiver.num.to_string()),
            ("DvReceptor", &receiver.vd),
            ("TipoDte", kind),
            ("FolioDte", &folio.to_string()),
            ("FechaEmisionDte", &issued_on.strftime("%d%m%Y").to_string()),
            ("MontoDte", &amount_total.to_string()),
        ],
    )
    .await
}

/// Returns the folio and issue date a query needs.
///
/// # Errors
///
/// Returns [`DteError::SiiRequest`] when the document has not been stamped.
pub(super) fn stamped(dte: &SiiDte) -> Result<(u32, Date), DteError> {
    match (dte.folio, dte.issued_on) {
        (Some(folio), Some(issued_on)) => Ok((folio, issued_on)),
        _ => Err(DteError::SiiRequest(
            "A document without folio and issue date cannot be queried.".to_owned(),
        )),
    }
}

/// Runs a query with the token of `owner`, appending the `Token` part every query ends with.
///
/// # Errors
///
/// Returns [`DteError::TokenInvalid`] when SII rejects a second token.
async fn query(
    owner: &Rut,
    service: &str,
    operation: &str,
    parts: &[(&str, &str)],
) -> laravel::Result<String> {
    let base = environment().soap_base_url().ok_or_else(|| {
        DteError::NoSiiEndpoint("Cannot resolve the WSDL URL without a SOAP base URL.".to_owned())
    })?;

    with_soap_token(owner, |token: Token| async move {
        let mut parts = parts.to_vec();
        parts.push(("Token", &token.value));

        let xml = call(base, service, operation, &parts, Some(&token)).await?;

        if rejects_token(&xml) {
            return Err(DteError::TokenInvalid(
                "SII SOAP token was invalidated (001/002/003).".to_owned(),
            )
            .into());
        }

        Ok(xml)
    })
    .await
}

/// Returns whether any `ESTADO` of the answer is one of the invalid token codes.
fn rejects_token(xml: &str) -> bool {
    XmlDocument::parse(xml.trim()).is_ok_and(|document| {
        document
            .find_by_name("ESTADO")
            .into_iter()
            .any(|node| INVALID_TOKEN_CODES.contains(&document.text(node).trim()))
    })
}

/// Calls an rpc/encoded operation of `{base}/DTEWS/{service}.jws` and returns the text of
/// `{operation}Return`.
///
/// # Errors
///
/// Returns [`DteError::SiiRequest`] for a failed response or one without that element.
async fn call(
    base: &str,
    service: &str,
    operation: &str,
    parts: &[(&str, &str)],
    token: Option<&Token>,
) -> laravel::Result<String> {
    let mut envelope = XmlWriter::new();
    envelope
        .raw("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
        .start("SOAP-ENV:Envelope")
        .attribute(
            "xmlns:SOAP-ENV",
            "http://schemas.xmlsoap.org/soap/envelope/",
        )
        .attribute("xmlns:xsd", "http://www.w3.org/2001/XMLSchema")
        .attribute("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
        .attribute(
            "SOAP-ENV:encodingStyle",
            "http://schemas.xmlsoap.org/soap/encoding/",
        )
        .start("SOAP-ENV:Body")
        .start(&format!("ns1:{operation}"))
        .attribute("xmlns:ns1", NAMESPACE);

    for (name, value) in parts {
        envelope
            .start(name)
            .attribute("xsi:type", "xsd:string")
            .text(value)
            .end();
    }

    let url = format!("{base}/DTEWS/{service}.jws");
    let response = post(&url, envelope.finish(), operation, token).await?;
    let result = format!("{operation}Return");

    response
        .find_by_name(&result)
        .first()
        .map(|&node| response.text(node))
        .ok_or_else(|| {
            DteError::SiiRequest(format!("The SII response has no {result} element.")).into()
        })
}

/// Posts a SOAP envelope, retrying transport and 5xx failures, and parses the answer with DTDs
/// forbidden.
///
/// # Errors
///
/// Returns [`DteError::TokenInvalid`] on a 401 and [`DteError::SiiRequest`] for any other failed
/// or unreadable response.
pub(super) async fn post(
    url: &str,
    envelope: String,
    operation: &str,
    token: Option<&Token>,
) -> laravel::Result<XmlDocument> {
    let response = send_retrying(&TRANSPORT_DELAYS, || {
        prepare(client::post(url), token)
            .header("SOAPAction", "\"\"")
            .body(envelope.clone().into_bytes(), "text/xml; charset=utf-8")
    })
    .await
    .map_err(|error| connection_failed(&error))?;

    if response.status() == 401 {
        return Err(DteError::TokenInvalid(
            "SII rejected the authentication token (401).".to_owned(),
        )
        .into());
    }

    if !response.successful() {
        return Err(DteError::SiiRequest(format!(
            "SII {operation} request failed with status {}.",
            response.status().as_u16()
        ))
        .into());
    }

    Ok(XmlDocument::parse_bytes(response.bytes())?)
}

/// Returns the trimmed text of the first element named `name` in an XML text.
fn element_text(document: &XmlDocument, name: &str) -> Option<String> {
    document
        .find_by_name(name)
        .first()
        .map(|&node| document.text(node).trim().to_owned())
}

/// Returns the state and the `value` element of an authentication answer; the value is empty
/// unless the state is OK.
///
/// # Errors
///
/// Returns [`DteError::SiiRequest`] for an answer without a state, or an OK one without value.
fn read_answer(xml: &str, value: &str, subject: &str) -> Result<(String, String), DteError> {
    let unreadable =
        || DteError::SiiRequest(format!("Unable to parse the SII {subject} response."));
    let document = XmlDocument::parse(xml.trim()).map_err(|_| unreadable())?;
    let state = element_text(&document, "ESTADO").ok_or_else(unreadable)?;

    if state != SiiAuthState::Ok.value() {
        return Ok((state, String::new()));
    }

    let found = element_text(&document, value)
        .filter(|text| !text.is_empty())
        .ok_or_else(unreadable)?;

    Ok((state, found))
}

/// Calls `CrSeed.getSeed` once.
///
/// # Errors
///
/// Returns the failures of the call and of reading the answer.
async fn call_seed(base: &str) -> laravel::Result<(String, String)> {
    let xml = call(base, "CrSeed", "getSeed", &[], None).await?;

    Ok(read_answer(&xml, "SEMILLA", "seed")?)
}

/// Obtains a seed, following the SII rules for its two failure states.
///
/// # Errors
///
/// Returns [`DteError::SeedUnavailable`] when the retries run out and [`DteError::SiiRequest`]
/// for an unexpected state.
async fn fetch_seed(base: &str) -> laravel::Result<String> {
    let (mut state, mut seed) = call_seed(base).await?;

    if state == SiiAuthState::SeedGenerationError.value() {
        (state, seed) = call_seed(base).await?;

        if state != SiiAuthState::Ok.value() {
            return Err(DteError::SeedUnavailable(format!(
                "SII seed is unavailable after retry (state '{state}')."
            ))
            .into());
        }
    }

    if state == SiiAuthState::SeedDatabaseError.value() {
        for delay in BUSY_DELAYS {
            task::sleep(Duration::from_secs(delay)).await;
            (state, seed) = call_seed(base).await?;

            if state != SiiAuthState::SeedDatabaseError.value() {
                break;
            }
        }

        if state != SiiAuthState::Ok.value() {
            return Err(DteError::SeedUnavailable(
                "SII seed is unavailable after multiple retries.".to_owned(),
            )
            .into());
        }
    }

    if state != SiiAuthState::Ok.value() {
        return Err(DteError::SiiRequest(format!(
            "SII returned an unexpected seed state '{state}'."
        ))
        .into());
    }

    Ok(seed)
}

/// Builds `<getToken>` around a seed and signs the whole document, the form both the SOAP and
/// the REST token exchange take.
///
/// # Errors
///
/// Returns [`DteError::Certificate`] when the key cannot sign.
pub(super) fn signed_seed(
    seed: &str,
    certificate: &DigitalCertificate,
) -> Result<String, DteError> {
    let mut writer = XmlWriter::new();
    writer
        .raw("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
        .start("getToken")
        .start("item")
        .element("Semilla", seed);

    let mut document = XmlDocument::parse(&writer.finish())?;
    sign_root(&mut document, certificate)?;

    Ok(document.to_xml())
}

/// Calls `GetTokenFromSeed.getToken`, waiting while the token is pending.
///
/// # Errors
///
/// Returns [`DteError::Authentication`] for a refused certificate or request and
/// [`DteError::SiiRequest`] when the token never arrives or the state is unexpected.
async fn exchange_seed(base: &str, signed: &str) -> laravel::Result<String> {
    let exchange = async || -> laravel::Result<(String, String)> {
        let parts = [("pszXml", signed)];
        let xml = call(base, "GetTokenFromSeed", "getToken", &parts, None).await?;

        Ok(read_answer(&xml, "TOKEN", "token")?)
    };

    let (mut state, mut token) = exchange().await?;

    if state == SiiAuthState::TokenPending.value() {
        for delay in BUSY_DELAYS {
            task::sleep(Duration::from_secs(delay)).await;
            (state, token) = exchange().await?;

            if state != SiiAuthState::TokenPending.value() {
                break;
            }
        }

        if state == SiiAuthState::TokenPending.value() {
            return Err(DteError::SiiRequest(
                "SII could not exchange the seed for a token after multiple retries.".to_owned(),
            )
            .into());
        }
    }

    if state == SiiAuthState::Ok.value() {
        return Ok(token);
    }

    if let Some(known) = SiiAuthState::client_errors()
        .iter()
        .find(|known| known.value() == state)
    {
        return Err(DteError::Authentication(format!(
            "SII rejected the token request (code {state}): {}",
            known.gloss()
        ))
        .into());
    }

    if state == SiiAuthState::CertificateRejected.value() {
        return Err(DteError::Authentication(
            "SII rejected the certificate: it is invalid, expired or the RUT is not enrolled."
                .to_owned(),
        )
        .into());
    }

    Err(DteError::SiiRequest(format!("SII returned an unexpected token state '{state}'.")).into())
}
