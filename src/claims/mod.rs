//! Acceptance, claim and goods receipt actions in the SII registry.
//!
//! An action is reserved on the document before SII is called, so two workers never send it
//! twice, and no transaction spans the call.

mod listener;
mod receipt;

pub(crate) use listener::email_receipt;
pub use receipt::CommercialReceiptBuilder;

use laracrust_rut::Rut;
use laravel::model::update;
use laravel::time::SignedDuration;
use laravel::time::civil::DateTime;

use crate::certificate::DigitalCertificate;
use crate::enums::{InboundDteStatus, ReclamoAction};
use crate::error::DteError;
use crate::events::{InboundDteAcknowledged, InboundDteAnswered};
use crate::gateways::ReclamoGateway;
use crate::models::SiiInboundDocument;

/// `claim_status` while the call to SII is in flight.
const SENDING: &str = "sending";

/// Answers received documents. The methods of [`SiiInboundDocument`] call these.
pub struct DteClaimService;

impl DteClaimService {
    /// Accepts the content of a document and returns the signed receipt.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::Claim`] for a document already answered or refused, or without
    /// receipt, and the failures of SII. Nothing is recorded then.
    pub async fn accept(
        &self,
        document: &mut SiiInboundDocument,
        signer: &Rut,
        location: &str,
        certificate: &DigitalCertificate,
        signed_at: Option<DateTime>,
    ) -> laravel::Result<String> {
        ensure_open(document)?;
        // Built first, so that a receipt that cannot be made stops before SII hears anything.
        let receipt =
            CommercialReceiptBuilder::build(document, signer, location, certificate, signed_at)?;

        transition(
            document,
            ReclamoAction::Accept,
            InboundDteStatus::CommercialAccepted,
        )
        .await?;

        InboundDteAcknowledged {
            document: document.clone(),
            receipt_xml: receipt.clone(),
        }
        .dispatch()
        .await?;

        Ok(receipt)
    }

    /// Claims against the content of a document.
    ///
    /// # Errors
    ///
    /// Returns what [`accept`](Self::accept) returns.
    pub async fn reject(&self, document: &mut SiiInboundDocument) -> laravel::Result<()> {
        transition(
            document,
            ReclamoAction::Reject,
            InboundDteStatus::CommercialRejected,
        )
        .await
    }

    /// Claims that the goods or service never arrived.
    ///
    /// # Errors
    ///
    /// Returns what [`accept`](Self::accept) returns.
    pub async fn reject_goods(&self, document: &mut SiiInboundDocument) -> laravel::Result<()> {
        transition(
            document,
            ReclamoAction::RejectGoods,
            InboundDteStatus::CommercialRejected,
        )
        .await
    }

    /// Claims that the goods arrived only in part.
    ///
    /// # Errors
    ///
    /// Returns what [`accept`](Self::accept) returns.
    pub async fn reject_partial(&self, document: &mut SiiInboundDocument) -> laravel::Result<()> {
        transition(
            document,
            ReclamoAction::RejectPartial,
            InboundDteStatus::CommercialRejected,
        )
        .await
    }

    /// Acknowledges receipt of the goods or service; the content can still be answered.
    ///
    /// # Errors
    ///
    /// Returns what [`accept`](Self::accept) returns.
    pub async fn confirm_goods_receipt(
        &self,
        document: &mut SiiInboundDocument,
    ) -> laravel::Result<()> {
        transition(
            document,
            ReclamoAction::GoodsReceipt,
            InboundDteStatus::GoodsReceipt,
        )
        .await
    }
}

/// Refuses documents already answered, forged or technically rejected.
fn ensure_open(document: &SiiInboundDocument) -> Result<(), DteError> {
    if document.status.is_terminal_state() {
        return Err(DteError::Claim(
            "The document has already been commercially claimed or accepted.".to_owned(),
        ));
    }

    Ok(())
}

/// Reserves the document, calls SII and records the answer; a failed call releases it.
async fn transition(
    document: &mut SiiInboundDocument,
    action: ReclamoAction,
    status: InboundDteStatus,
) -> laravel::Result<()> {
    ensure_open(document)?;

    let taken = || {
        DteError::Claim(format!(
            "The document [{}] has already been commercially claimed or accepted.",
            document.id
        ))
    };
    let stored = SiiInboundDocument::query()
        .use_write_connection()
        .find_or_fail(document.id)
        .await?;
    let previous = stored.claim_status.clone();
    // A reservation left by a dead process is taken over, so the legal deadline is not lost.
    let stale = laravel::now().timestamp() - SignedDuration::from_secs(600);

    if previous.as_deref() == Some(SENDING) && stored.updated_at.is_some_and(|at| at > stale) {
        return Err(taken().into());
    }

    let unchanged = match &previous {
        Some(value) if value != SENDING => SiiInboundDocument::claim_status.eq(value.clone()),
        Some(_) => {
            SiiInboundDocument::claim_status.eq(SENDING) & SiiInboundDocument::updated_at.le(stale)
        }
        None => SiiInboundDocument::claim_status.is_null(),
    };
    let reserved = update!(
        SiiInboundDocument::query().filter(
            SiiInboundDocument::id.eq(document.id)
                & unchanged
                & SiiInboundDocument::status.eq(stored.status)
                & SiiInboundDocument::status.ne(InboundDteStatus::CommercialAccepted)
                & SiiInboundDocument::status.ne(InboundDteStatus::CommercialRejected)
                & SiiInboundDocument::status.ne(InboundDteStatus::Forged)
                & SiiInboundDocument::status.ne(InboundDteStatus::TechnicalRejected)
        ) {
            claim_status: Some(SENDING.to_owned()),
        }
    )
    .await?;

    if reserved < 1 {
        return Err(taken().into());
    }

    if let Err(error) = ReclamoGateway.claim(document, action).await {
        let previous = previous.filter(|value| value != SENDING);
        update!(SiiInboundDocument::query().filter(SiiInboundDocument::id.eq(document.id)) {
            claim_status: previous,
        })
        .await?;

        return Err(error);
    }

    // The value PHP stores, so that both packages read the same database.
    let code = action.value().to_owned();
    update!(document {
        status,
        claim_status: Some(code),
        claimed_at: Some(laravel::now().timestamp()),
    })
    .await?;

    InboundDteAnswered {
        document: document.clone(),
    }
    .dispatch()
    .await?;

    Ok(())
}

impl SiiInboundDocument {
    /// Accepts the content of this vendor document and returns the signed receipt.
    ///
    /// # Errors
    ///
    /// Returns what [`DteClaimService::accept`] returns.
    pub async fn accept(
        &mut self,
        signer: &Rut,
        location: &str,
        certificate: &DigitalCertificate,
        signed_at: Option<DateTime>,
    ) -> laravel::Result<String> {
        DteClaimService
            .accept(self, signer, location, certificate, signed_at)
            .await
    }

    /// Claims against the content.
    ///
    /// # Errors
    ///
    /// Returns what [`DteClaimService::reject`] returns.
    pub async fn reject(&mut self) -> laravel::Result<()> {
        DteClaimService.reject(self).await
    }

    /// Claims that nothing arrived.
    ///
    /// # Errors
    ///
    /// Returns what [`DteClaimService::reject_goods`] returns.
    pub async fn reject_goods(&mut self) -> laravel::Result<()> {
        DteClaimService.reject_goods(self).await
    }

    /// Claims a partial delivery.
    ///
    /// # Errors
    ///
    /// Returns what [`DteClaimService::reject_partial`] returns.
    pub async fn reject_partial(&mut self) -> laravel::Result<()> {
        DteClaimService.reject_partial(self).await
    }

    /// Acknowledges receipt of the goods or service.
    ///
    /// # Errors
    ///
    /// Returns what [`DteClaimService::confirm_goods_receipt`] returns.
    pub async fn confirm_goods_receipt(&mut self) -> laravel::Result<()> {
        DteClaimService.confirm_goods_receipt(self).await
    }
}
