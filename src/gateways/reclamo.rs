//! The registry of acceptances and claims of received documents (Ley 19.983).

use laracrust_rut::Rut;

use super::soap::post;
use super::{INVALID_TOKEN_CODES, environment, with_soap_token};
use crate::data::Token;
use crate::enums::ReclamoAction;
use crate::error::DteError;
use crate::models::SiiInboundDocument;
use crate::xml::{XmlDocument, XmlWriter};

/// Namespace of the claim registry service.
const NAMESPACE: &str = "http://ws.registroreclamodte.diii.sdi.sii.cl";

/// What the registry answers about a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimReply {
    /// Result code; `0` means the action was recorded and `-1` that the answer had none.
    pub code: i32,
    /// SII's explanation.
    pub description: String,
    /// Events of the document, only answered to a history request.
    pub events: Vec<ClaimEvent>,
}

/// One event recorded on a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimEvent {
    /// Event code, such as `ACD` or `NCA`.
    pub code: String,
    /// SII's explanation.
    pub description: String,
    /// Number of the RUT that recorded it.
    pub responsible_rut: String,
    /// Verification digit of that RUT.
    pub responsible_digit: String,
    /// Moment as SII writes it, `DD-MM-YYYY HH:MM:SS`.
    pub date: String,
}

/// Accepts, claims and queries documents received from vendors.
///
/// Calls run with the SOAP token of the receiver, replaced once when SII rejects it.
pub struct ReclamoGateway;

impl ReclamoGateway {
    /// Accepts the content of a vendor invoice (`ACD`).
    ///
    /// # Errors
    ///
    /// Returns what [`claim`](Self::claim) returns.
    pub async fn accept(&self, document: &SiiInboundDocument) -> laravel::Result<()> {
        self.claim(document, ReclamoAction::Accept).await
    }

    /// Claims against the content of a vendor invoice (`RCD`).
    ///
    /// # Errors
    ///
    /// Returns what [`claim`](Self::claim) returns.
    pub async fn reject(&self, document: &SiiInboundDocument) -> laravel::Result<()> {
        self.claim(document, ReclamoAction::Reject).await
    }

    /// Claims that the goods or service never arrived (`RFT`).
    ///
    /// # Errors
    ///
    /// Returns what [`claim`](Self::claim) returns.
    pub async fn reject_goods(&self, document: &SiiInboundDocument) -> laravel::Result<()> {
        self.claim(document, ReclamoAction::RejectGoods).await
    }

    /// Claims that the goods or service arrived only in part (`RFP`).
    ///
    /// # Errors
    ///
    /// Returns what [`claim`](Self::claim) returns.
    pub async fn reject_partial(&self, document: &SiiInboundDocument) -> laravel::Result<()> {
        self.claim(document, ReclamoAction::RejectPartial).await
    }

    /// Acknowledges receipt of the goods or service (`ERM`).
    ///
    /// # Errors
    ///
    /// Returns what [`claim`](Self::claim) returns.
    pub async fn confirm_goods_receipt(
        &self,
        document: &SiiInboundDocument,
    ) -> laravel::Result<()> {
        self.claim(document, ReclamoAction::GoodsReceipt).await
    }

    /// Records an action on a vendor invoice with `ingresarAceptacionReclamoDoc`.
    ///
    /// The code sent is the one SII documents for the meaning of the action, which for the goods
    /// actions is not [`ReclamoAction::value`]. In `local` and `testing` nothing is sent.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] when SII answers a code other than `0`,
    /// [`DteError::TokenInvalid`] when a second token is rejected, and the failures of
    /// authenticating and of the call.
    pub async fn claim(
        &self,
        document: &SiiInboundDocument,
        action: ReclamoAction,
    ) -> laravel::Result<()> {
        if environment().reclamo_base_url().is_none() {
            return Ok(());
        }

        let reply = self
            .send(
                "ingresarAceptacionReclamoDoc",
                document,
                Some(sii_code(action)),
            )
            .await?;
        let reply = read_reply(&reply);

        if reply.code != 0 {
            return Err(DteError::SiiRequest(format!(
                "SII Reclamo WS returned non-zero status {} for document {}/{}.",
                reply.code,
                document.issuer.format_basic(),
                document.folio,
            ))
            .into());
        }

        Ok(())
    }

    /// Lists the events recorded on a document with `listarEventosHistDoc`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NoSiiEndpoint`] in `local` and `testing`, and the failures of the call.
    pub async fn history(&self, document: &SiiInboundDocument) -> laravel::Result<ClaimReply> {
        let reply = self.send("listarEventosHistDoc", document, None).await?;

        Ok(read_reply(&reply))
    }

    /// Asks with `consultarDocDteCedible` whether a document can be ceded.
    ///
    /// # Errors
    ///
    /// Returns what [`history`](Self::history) returns.
    pub async fn assignability(
        &self,
        document: &SiiInboundDocument,
    ) -> laravel::Result<ClaimReply> {
        let reply = self.send("consultarDocDteCedible", document, None).await?;

        Ok(read_reply(&reply))
    }

    /// Returns when SII received a document, `DD-MM-YYYY HH:MM:SS`, with
    /// `consultarFechaRecepcionSii`.
    ///
    /// # Errors
    ///
    /// Returns what [`history`](Self::history) returns.
    pub async fn reception_date(&self, document: &SiiInboundDocument) -> laravel::Result<String> {
        let reply = self
            .send("consultarFechaRecepcionSii", document, None)
            .await?;

        Ok(reply
            .find_by_name("return")
            .first()
            .map(|&node| reply.text(node).trim().to_owned())
            .unwrap_or_default())
    }

    /// Calls a document/literal operation about `document` and returns the parsed answer.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NoSiiEndpoint`] without an address, [`DteError::TokenInvalid`] when a
    /// second token is rejected, and the failures of the call.
    async fn send(
        &self,
        operation: &str,
        document: &SiiInboundDocument,
        action: Option<&str>,
    ) -> laravel::Result<XmlDocument> {
        let url = environment().reclamo_base_url().ok_or_else(|| {
            DteError::NoSiiEndpoint(
                "The claim registry is not contacted in this environment.".to_owned(),
            )
        })?;
        let envelope = envelope(
            operation,
            &document.issuer,
            document.document_type,
            document.folio,
            action,
        );

        let envelope = envelope.as_str();

        with_soap_token(&document.receiver, |token: Token| async move {
            let reply = post(url, envelope.to_owned(), operation, Some(&token)).await?;
            let rejected = reply
                .find_by_name("codResp")
                .into_iter()
                .any(|node| INVALID_TOKEN_CODES.contains(&reply.text(node).trim()));

            if rejected {
                return Err(DteError::TokenInvalid(
                    "SII Reclamo WS rejected the authentication token.".to_owned(),
                )
                .into());
            }

            Ok(reply)
        })
        .await
    }
}

/// Returns the code the SII manual gives to what an action means.
///
/// The values of [`ReclamoAction`] come from PHP, which sends `ERM` (receipt of the goods) to
/// claim that they never arrived and `RMA`, which SII does not define, to acknowledge them.
fn sii_code(action: ReclamoAction) -> &'static str {
    match action {
        ReclamoAction::RejectGoods => "RFT",
        ReclamoAction::GoodsReceipt => "ERM",
        ReclamoAction::Accept | ReclamoAction::Reject | ReclamoAction::RejectPartial => {
            action.value()
        }
    }
}

/// Writes the request of an operation, naming the document by issuer, type and folio.
fn envelope(
    operation: &str,
    issuer: &Rut,
    document_type: u8,
    folio: u32,
    action: Option<&str>,
) -> String {
    let mut writer = XmlWriter::new();
    writer
        .raw("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
        .start("soapenv:Envelope")
        .attribute("xmlns:soapenv", "http://schemas.xmlsoap.org/soap/envelope/")
        .attribute("xmlns:ws", NAMESPACE)
        .start("soapenv:Body")
        .start(&format!("ws:{operation}"))
        .element("rutEmisor", &issuer.num.to_string())
        .element("dvEmisor", &issuer.vd.to_ascii_uppercase())
        .element("tipoDoc", &document_type.to_string())
        .element("folio", &folio.to_string());

    if let Some(action) = action {
        writer.element("accionDoc", action);
    }

    writer.finish()
}

/// Reads the `return` element of an answer.
fn read_reply(document: &XmlDocument) -> ClaimReply {
    let child = |parent, name: &str| {
        document
            .children_named(parent, name)
            .first()
            .map(|&node| document.text(node).trim().to_owned())
            .unwrap_or_default()
    };
    let Some(&answer) = document.find_by_name("return").first() else {
        return ClaimReply {
            code: -1,
            description: String::new(),
            events: Vec::new(),
        };
    };

    ClaimReply {
        code: child(answer, "codResp").parse().unwrap_or(-1),
        description: child(answer, "descResp"),
        events: document
            .children_named(answer, "listaEventosDoc")
            .into_iter()
            .map(|event| ClaimEvent {
                code: child(event, "codEvento"),
                description: child(event, "descEvento"),
                responsible_rut: child(event, "rutResponsable"),
                responsible_digit: child(event, "dvResponsable"),
                date: child(event, "fechaEvento"),
            })
            .collect(),
    }
}
