//! An issued document and its lifecycle.

mod annulment;
mod cession;
mod corrections;
mod pdf;
mod replication;
mod retry;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use laracrust_rut::Rut;
use laravel::db::{self, Condition, Json};
use laravel::model::{
    BelongsTo, Faker, HasMany, HasOne, IntoCreate, create, factory, model, update,
};
use laravel::time::civil::Date;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{
    SiiAecCession, SiiCaf, SiiDteEnvelope, SiiDtePayload, SiiDteReference, SiiIecv,
    TotalsCalculator, shared::company_rut,
};
use crate::config::DteConfig;
use crate::data::{Item, Taxes};
use crate::enums::{DteStatus, DteType};
use crate::error::DteError;
use crate::events::DteFailed;

/// Why the last compilation or upload failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DteFailure {
    /// Step that failed.
    pub stage: String,
    /// Kind of error, when it was one.
    pub exception: Option<String>,
    /// Error message.
    pub error: String,
}

/// A document the application issues.
///
/// Only drafts can change. [`SiiDte::save_draft`] recalculates the totals before writing; PHP
/// does it in a hidden `saving` hook.
#[model]
pub struct SiiDte {
    /// Row key.
    pub id: i64,
    /// CAF the folio came from.
    pub sii_caf_id: Option<i64>,
    /// Envelope it was packed in.
    pub sii_dte_envelope_id: Option<i64>,
    /// Sales or purchase book that filed it.
    pub sii_iecv_id: Option<i64>,
    /// Application data.
    pub metadata: Option<Json<Map<String, Value>>>,
    /// Times it was repacked.
    #[default]
    pub pack_retries: u8,
    /// Who issues it.
    #[embed]
    pub issuer: Rut,
    /// Who receives it.
    #[embed]
    pub receiver: Rut,
    /// SII code of the kind of document; read it with [`SiiDte::dte_type`].
    pub document_type: u8,
    /// Folio, once one is allocated.
    pub folio: Option<u32>,
    /// Issue date.
    pub issued_on: Option<Date>,
    /// Taxable amount.
    #[default]
    pub amount_net: i64,
    /// Exempt amount.
    #[default]
    pub amount_exempt: i64,
    /// IVA.
    #[default]
    pub amount_taxes: i64,
    /// Additional taxes by SII code.
    pub taxes: Option<Json<Taxes>>,
    /// Whether the IVA is of common use.
    #[default]
    pub iva_common_use: bool,
    /// Total.
    #[default]
    pub amount_total: i64,
    /// Lifecycle status.
    #[default]
    pub status: DteStatus,
    /// When the receiver acknowledged it.
    pub acknowledged_at: Option<Timestamp>,
    /// When SII accepted it.
    pub accepted_at: Option<Timestamp>,
    /// Repairs SII reported on an accepted document.
    pub repairs: Option<Json<Value>>,
    /// Why the last attempt failed.
    pub failure: Option<Json<DteFailure>>,
    /// When SII rejected it.
    pub rejected_at: Option<Timestamp>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// CAF of the folio.
    #[belongs_to(foreign_key = "sii_caf_id")]
    pub caf: BelongsTo<Option<SiiCaf>>,
    /// Envelope that carries it.
    #[belongs_to(foreign_key = "sii_dte_envelope_id")]
    pub envelope: BelongsTo<Option<SiiDteEnvelope>>,
    /// Book that filed it.
    #[belongs_to(foreign_key = "sii_iecv_id")]
    pub iecv: BelongsTo<Option<SiiIecv>>,
    /// Payload blocks and XML.
    #[has_one]
    pub payload: HasOne<Option<SiiDtePayload>>,
    /// Cessions of the invoice.
    #[has_many]
    pub aec_cessions: HasMany<SiiAecCession>,
    /// Documents it refers to.
    #[has_many]
    pub references: HasMany<SiiDteReference>,
    /// Rows of other documents that refer to it.
    #[has_many(foreign_key = "target_dte_id")]
    pub referenced_by: HasMany<SiiDteReference>,
}

status_model!(SiiDte, DteStatus);

/// Builds [`SiiDte`] rows for tests and seeders.
#[factory(SiiDte)]
pub struct SiiDteFactory;

impl SiiDteFactory {
    /// A draft invoice with consistent random amounts.
    fn definition(fake: &mut Faker) -> impl IntoCreate<SiiDte> {
        let net: i64 = fake.number(1000..=1_000_000);
        let tax = (net as f64 * 0.19).round() as i64;

        create!(SiiDte {
            issuer: company_rut(),
            receiver: company_rut(),
            document_type: DteType::Invoice.code() as u8,
            folio: Some(fake.unique().number(1..=999_999_999)),
            issued_on: Some(fake.past_date(30.days())),
            amount_net: net,
            amount_exempt: 0,
            amount_taxes: tax,
            amount_total: net + tax,
            status: DteStatus::Draft,
        })
    }

    /// Sent to SII.
    #[must_use]
    pub fn sent(self) -> Self {
        self.state(|dte, _| dte.status(DteStatus::Sent))
    }

    /// Rejected by SII.
    #[must_use]
    pub fn rejected(self) -> Self {
        self.state(|dte, _| dte.status(DteStatus::Rejected))
    }

    /// Accepted by SII.
    #[must_use]
    pub fn accepted(self) -> Self {
        self.state(|dte, _| dte.status(DteStatus::Accepted))
    }

    /// Of the given kind.
    #[must_use]
    pub fn of_type(self, document_type: DteType) -> Self {
        self.state(move |dte, _| dte.document_type(document_type.code() as u8))
    }

    /// An invoice.
    #[must_use]
    pub fn invoice(self) -> Self {
        self.of_type(DteType::Invoice)
    }

    /// An exempt invoice.
    #[must_use]
    pub fn exempt_invoice(self) -> Self {
        self.of_type(DteType::InvoiceExempt)
    }

    /// A receipt.
    #[must_use]
    pub fn receipt(self) -> Self {
        self.of_type(DteType::Receipt)
    }

    /// An exempt receipt.
    #[must_use]
    pub fn exempt_receipt(self) -> Self {
        self.of_type(DteType::ExemptReceipt)
    }

    /// An invoice liquidation.
    #[must_use]
    pub fn invoice_liquidation(self) -> Self {
        self.of_type(DteType::InvoiceLiquidation)
    }

    /// A purchase invoice.
    #[must_use]
    pub fn purchase_invoice(self) -> Self {
        self.of_type(DteType::PurchaseInvoice)
    }

    /// A dispatch guide.
    #[must_use]
    pub fn dispatch_guide(self) -> Self {
        self.of_type(DteType::DispatchGuide)
    }

    /// A debit note.
    #[must_use]
    pub fn debit_note(self) -> Self {
        self.of_type(DteType::DebitNote)
    }

    /// A credit note.
    #[must_use]
    pub fn credit_note(self) -> Self {
        self.of_type(DteType::CreditNote)
    }

    /// Folios in sequence from `start`, counted over the rows of this factory.
    #[must_use]
    pub fn serialized(self, start: u32) -> Self {
        let next = Arc::new(AtomicU32::new(start));

        self.state(move |dte, _| dte.folio(Some(next.fetch_add(1, Ordering::Relaxed))))
    }
}

impl SiiDte {
    /// The kind of document.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::UnknownDocumentType`] when the stored code is not an SII one.
    pub fn dte_type(&self) -> Result<DteType, DteError> {
        DteType::from_code(u32::from(self.document_type))
            .ok_or(DteError::UnknownDocumentType(self.document_type))
    }

    /// The items of the stored payload; empty when there is none.
    ///
    /// # Errors
    ///
    /// Fails when the database can't be read.
    pub async fn items(&self) -> laravel::Result<Vec<Item>> {
        let payload = self.stored_payload().await?;

        Ok(payload
            .and_then(|payload| payload.detail_items)
            .map(|block| block.0.items)
            .unwrap_or_default())
    }

    /// The payload row, if the document has one.
    async fn stored_payload(&self) -> laravel::Result<Option<SiiDtePayload>> {
        SiiDtePayload::query()
            .use_write_connection()
            .filter(SiiDtePayload::sii_dte_id.eq(self.id))
            .first()
            .await
    }

    /// Recomputes the amounts from the blocks of `payload`, into both structs without saving.
    ///
    /// # Errors
    ///
    /// Fails for an unknown document type or a wrong IVA rate.
    pub fn recalculate_totals(&mut self, payload: &mut SiiDtePayload) -> laravel::Result<()> {
        let blocks = payload.blocks();
        let mut totals = TotalsCalculator::from_config()?.calculate(
            &blocks.detail_items.items,
            &blocks.global_modifiers.items,
            self.dte_type()?,
            blocks
                .header_id_doc
                .and_then(|id_doc| id_doc.exempt_amount_override),
            None,
        );

        totals.non_billable = blocks.header_totals.map_or(0, |stored| stored.non_billable);

        self.amount_net = totals.net;
        self.amount_exempt = totals.exempt;
        self.amount_taxes = totals.tax;
        self.amount_total = totals.total;
        self.taxes = (!totals.taxes.is_empty()).then(|| Json(totals.taxes.clone()));
        payload.header_totals = Some(Json(totals));

        Ok(())
    }

    /// Recalculates the totals of a draft and writes it with its payload, all or nothing. The
    /// status is not written; use [`SiiDte::transition_to`].
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NotDraft`] when the stored document is no longer a draft, writing
    /// nothing; fails when the rows can't be read or written.
    pub async fn save_draft(&mut self, payload: &mut SiiDtePayload) -> laravel::Result<()> {
        db::transaction(async |_| {
            let mut stored = Self::query()
                .lock_for_update()
                .find_or_fail(self.id)
                .await?;

            if stored.status != DteStatus::Draft {
                return Err(DteError::NotDraft.into());
            }

            self.recalculate_totals(payload)?;

            update!(stored {
                issuer: self.issuer.clone(),
                receiver: self.receiver.clone(),
                document_type: self.document_type,
                folio: self.folio,
                issued_on: self.issued_on,
                iva_common_use: self.iva_common_use,
                metadata: self.metadata.clone(),
                amount_net: self.amount_net,
                amount_exempt: self.amount_exempt,
                amount_taxes: self.amount_taxes,
                amount_total: self.amount_total,
                taxes: self.taxes.clone(),
            })
            .await?;

            payload.save_blocks().await
        })
        .await?;

        Ok(())
    }

    /// Returns the document to draft after a failed step, clearing its envelope and XML, and
    /// returns the stored row. A final or vanished document is returned unchanged.
    ///
    /// The folio is dropped, never returned to the CAF, when SII or the receiver may have seen
    /// it. [`DteFailed`] is dispatched after the commit.
    ///
    /// # Errors
    ///
    /// Fails, leaving everything as it was, when the rows can't be written.
    pub async fn fail_to_draft(
        &self,
        stage: &str,
        exception: Option<&str>,
        error: &str,
    ) -> laravel::Result<Self> {
        crate::boxed(async move {
            let result = db::transaction(async |_| {
                let fresh = Self::query()
                    .lock_for_update()
                    .filter(Self::id.eq(self.id))
                    .first()
                    .await?;
                let Some(mut fresh) = fresh.filter(|row| !row.status.is_terminal_state()) else {
                    return Ok(self.clone());
                };
                let consumed = fresh.acknowledged_at.is_some() || fresh.pack_retries > 0;
                let (folio, sii_caf_id) = if consumed {
                    (None, None)
                } else {
                    (fresh.folio, fresh.sii_caf_id)
                };
                let failure = DteFailure {
                    stage: stage.to_owned(),
                    exception: exception.map(str::to_owned),
                    error: error.to_owned(),
                };

                update!(fresh {
                    status: DteStatus::Draft,
                    sii_dte_envelope_id: None::<i64>,
                    failure: Some(Json(failure)),
                    folio,
                    sii_caf_id,
                })
                .await?;

                if let Some(mut payload) = fresh.stored_payload().await? {
                    update!(payload {
                        xml: None::<String>
                    })
                    .await?;
                }

                DteFailed { dte: fresh.clone() }.dispatch().await?;

                Ok(fresh)
            })
            .await;

            if let Err(failed) = &result {
                tracing::error!(
                    flow = "dte-failure-recovery",
                    dte_id = self.id,
                    error = %failed,
                    "DTE failure recovery failed, rolling back to the pre-failure state."
                );
            }

            result
        })
        .await
    }

    /// A credit note that already annuls, or is about to annul, this document.
    ///
    /// # Errors
    ///
    /// Fails when the database can't be read.
    pub async fn conflicting_annulment_credit_note(
        &self,
    ) -> laravel::Result<Option<SiiDteReference>> {
        let credit_note = Self::where_document_type(DteType::CreditNote)
            & Self::status.is_in(DteStatus::annulment_conflicting_values().to_vec());

        SiiDteReference::query()
            .filter(SiiDteReference::target_dte_id.eq(self.id))
            .filter(SiiDteReference::reference_code.eq(1_u8))
            .has_where(SiiDteReference::dte, credit_note)
            .first()
            .await
    }

    /// Whether anything but a new folio is needed to try again.
    #[must_use]
    pub fn is_retryable_with_same_folio(&self) -> bool {
        self.status.is_retryable_with_same_folio()
    }

    /// Whether a copy with a new folio can be made, which only rejected documents need.
    #[must_use]
    pub fn is_replicable(&self) -> bool {
        self.status == DteStatus::Rejected
    }

    /// Whether it can be tried again, with this folio or a new one.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        self.is_retryable_with_same_folio() || self.is_replicable()
    }

    /// Times it may still be repacked; `None` when its status is not retryable.
    #[must_use]
    pub fn remaining_pack_retries(&self) -> Option<u32> {
        if self.status.is_not_retryable() {
            return None;
        }

        let max = laravel::config()
            .section::<DteConfig>()
            .envelopes
            .max_retries;

        Some(max.saturating_sub(u32::from(self.pack_retries)))
    }

    /// Whether SII can no longer be told to change it.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.status != DteStatus::Draft
    }

    /// Whether SII accepted it and reported repairs.
    #[must_use]
    pub fn is_accepted_with_repairs(&self) -> bool {
        self.status == DteStatus::Accepted && filled(&self.repairs)
    }

    /// Whether a failure is recorded.
    #[must_use]
    pub fn has_failure(&self) -> bool {
        self.failure.is_some()
    }

    /// Whether its folio was annulled on its CAF.
    ///
    /// # Errors
    ///
    /// Fails when the database can't be read.
    pub async fn is_folio_annulled(&self) -> laravel::Result<bool> {
        let (Some(caf_id), Some(folio)) = (self.sii_caf_id, self.folio) else {
            return Ok(false);
        };
        let Some(caf) = SiiCaf::query()
            .filter(SiiCaf::id.eq(caf_id))
            .first()
            .await?
        else {
            return Ok(false);
        };

        Ok(caf.folio_annuled.is_some_and(|ranges| {
            ranges
                .0
                .iter()
                .any(|&[from, to]| (from..=to).contains(&folio))
        }))
    }

    /// Matches documents SII reported repairs on.
    pub fn has_repairs() -> Condition {
        Self::repairs.is_not_null()
    }

    /// Matches documents without repairs.
    pub fn lacks_repairs() -> Condition {
        Self::repairs.is_null()
    }

    /// Matches documents of one kind.
    pub fn where_document_type(document_type: DteType) -> Condition {
        Self::document_type.eq(document_type.code() as u8)
    }

    /// Matches documents waiting to be processed.
    pub fn where_pending() -> Condition {
        Self::where_status(DteStatus::Pending)
    }

    /// Matches accepted documents.
    pub fn where_accepted() -> Condition {
        Self::where_status(DteStatus::Accepted)
    }

    /// Matches invoices.
    pub fn where_invoices() -> Condition {
        Self::where_document_type(DteType::Invoice)
    }

    /// Matches exempt invoices.
    pub fn where_exempt_invoices() -> Condition {
        Self::where_document_type(DteType::InvoiceExempt)
    }

    /// Matches receipts.
    pub fn where_receipts() -> Condition {
        Self::where_document_type(DteType::Receipt)
    }

    /// Matches credit notes.
    pub fn where_credit_notes() -> Condition {
        Self::where_document_type(DteType::CreditNote)
    }

    /// Matches debit notes.
    pub fn where_debit_notes() -> Condition {
        Self::where_document_type(DteType::DebitNote)
    }

    /// Matches dispatch guides.
    pub fn where_dispatch_guides() -> Condition {
        Self::where_document_type(DteType::DispatchGuide)
    }

    /// Matches invoice liquidations.
    pub fn where_invoice_liquidations() -> Condition {
        Self::where_document_type(DteType::InvoiceLiquidation)
    }

    /// Matches purchase invoices.
    pub fn where_purchase_invoices() -> Condition {
        Self::where_document_type(DteType::PurchaseInvoice)
    }
}

/// Whether a stored JSON value says something, as PHP `filled` reads it.
pub(crate) fn filled(value: &Option<Json<Value>>) -> bool {
    value.as_ref().is_some_and(|value| match &value.0 {
        Value::Null => false,
        Value::Array(list) => !list.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::String(text) => !text.trim().is_empty(),
        _ => true,
    })
}
