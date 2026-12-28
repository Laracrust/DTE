//! SOAP and REST access to the SII services.
//!
//! Each gateway resolves its address from the configured
//! [environment](crate::enums::DteEnvironment): certification and production reach SII, while
//! `local` and `testing` answer uploads and REST calls with fake values and refuse SOAP.
//! Requests go through [`laravel::http::client`], so `client::fake()` intercepts all of them.
//!
//! No token is ever written to a log or an error.

mod books;
mod reclamo;
mod rest;
mod soap;
mod token;
mod upload;

pub use books::IecvGateway;
pub use reclamo::{ClaimEvent, ClaimReply, ReclamoGateway};
pub use rest::{BoletaRestGateway, RestAuthGateway};
pub use soap::SoapGateway;
pub use token::TokenAuthenticator;
pub use upload::UploadGateway;

use std::time::Duration;

use laracrust_rut::Rut;
use laravel::http::client::{Error as ClientError, PendingRequest, Response};
use laravel::task;

use crate::config::DteConfig;
use crate::config::endpoints::{TOKEN_COOKIE, USER_AGENT, USER_AGENT_HEADER};
use crate::contracts::TokenProvider;
use crate::data::Token;
use crate::enums::DteEnvironment;
use crate::error::DteError;
use crate::models::{SiiDte, SiiDteEnvelope, SiiIecv, SiiInboundDocument};

/// Status codes with which SII says a token is inactive or invalid.
const INVALID_TOKEN_CODES: [&str; 3] = ["001", "002", "003"];

/// Returns the environment the package operates in.
fn environment() -> DteEnvironment {
    let config = laravel::config();
    let name = config.section::<DteConfig>().environment.as_deref();

    DteEnvironment::resolve(name, &config.app.env)
}

/// Adds the user agent SII demands and, for authenticated calls, the token cookie.
fn prepare(request: PendingRequest, token: Option<&Token>) -> PendingRequest {
    let request = request.header(USER_AGENT_HEADER, USER_AGENT);

    match token {
        Some(token) => request.header("Cookie", format!("{TOKEN_COOKIE}={}", token.value)),
        None => request,
    }
}

/// Sends a request, sending it again after each of `delays` (seconds) while the failure is one
/// that may pass: no response at all, or a 5xx status.
///
/// # Errors
///
/// Returns the client failure of the last attempt.
async fn send_retrying(
    delays: &[u64],
    request: impl Fn() -> PendingRequest,
) -> Result<Response, ClientError> {
    let mut outcome = request().await;

    for &delay in delays {
        let transient = match &outcome {
            Ok(response) => response.server_error(),
            Err(error) => matches!(error, ClientError::Connection(_)),
        };

        if !transient {
            break;
        }

        task::sleep(Duration::from_secs(delay)).await;
        outcome = request().await;
    }

    outcome
}

/// Turns a request that got no usable response into the package error, keeping the cause in the
/// log.
fn connection_failed(error: &ClientError) -> DteError {
    tracing::debug!(%error, "SII connection failed");

    DteError::SiiRequest("SII connection failed".to_owned())
}

/// Returns whether `error` says SII no longer accepts the token.
fn is_token_invalid(error: &laravel::Error) -> bool {
    matches!(
        error.downcast_ref::<DteError>(),
        Some(DteError::TokenInvalid(_))
    )
}

/// Runs `request` with the SOAP token of `issuer`, authenticating once more and running it again
/// when SII rejects that token.
///
/// # Errors
///
/// Returns the failure of authenticating or of `request`.
async fn with_soap_token<T, F>(issuer: &Rut, request: impl Fn(Token) -> F) -> laravel::Result<T>
where
    F: Future<Output = laravel::Result<T>>,
{
    let tokens = laravel::resolve::<dyn TokenProvider>().await?;

    match request(tokens.token(issuer, None).await?).await {
        Err(error) if is_token_invalid(&error) => {
            request(tokens.refresh(issuer, None).await?).await
        }
        outcome => outcome,
    }
}

/// The REST counterpart of [`with_soap_token`].
///
/// # Errors
///
/// Returns the failure of authenticating or of `request`.
async fn with_rest_token<T, F>(issuer: &Rut, request: impl Fn(Token) -> F) -> laravel::Result<T>
where
    F: Future<Output = laravel::Result<T>>,
{
    match request(TokenAuthenticator.rest_token(issuer, None).await?).await {
        Err(error) if is_token_invalid(&error) => {
            request(TokenAuthenticator.refresh_rest(issuer, None).await?).await
        }
        outcome => outcome,
    }
}

/// Reads the certificate of `issuer` from the bound resolver.
///
/// # Errors
///
/// Returns [`DteError::Certificate`] when there is none.
async fn certificate_of(issuer: &Rut) -> laravel::Result<crate::certificate::DigitalCertificate> {
    let resolver = laravel::resolve::<dyn crate::contracts::CertificateResolver>().await?;

    resolver.certificate(issuer.clone()).await?.ok_or_else(|| {
        DteError::Certificate(format!(
            "No digital certificate resolved for issuer {}",
            issuer.format_basic()
        ))
        .into()
    })
}

/// Jobs and commands await the gateways inside `Send` futures, so these must stay `Send`; an
/// async closure in a token wrapper breaks this.
const _: () = {
    fn send<T: Send>(_: T) {}

    #[allow(dead_code)]
    fn gateway_futures(
        rut: &Rut,
        dte: &SiiDte,
        envelope: &SiiDteEnvelope,
        book: &SiiIecv,
        document: &SiiInboundDocument,
        text: &str,
    ) {
        send(SoapGateway.envelope_status(rut, text));
        send(SoapGateway.document_status(dte));
        send(UploadGateway.upload(envelope, text));
        send(BoletaRestGateway.upload(envelope, text));
        send(BoletaRestGateway.track_status(envelope));
        send(BoletaRestGateway.document_status(dte));
        send(IecvGateway.upload(rut, rut, text));
        send(IecvGateway.status(book));
        send(ReclamoGateway.accept(document));
        send(ReclamoGateway.history(document));
    }
};
