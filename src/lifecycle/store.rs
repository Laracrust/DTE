//! The default [`DocumentStore`]: the database.

use async_trait::async_trait;
use laravel::db::{self, Json};
use laravel::model::{create, update};

use crate::contracts::{DocumentStore, NewDocument};
use crate::data::ReferenceDocumentType;
use crate::enums::{DteStatus, DteType};
use crate::error::DteError;
use crate::models::{SiiDte, SiiDtePayload, SiiDteReference};

/// Writes the document, its payload and its references, all or nothing.
pub(crate) struct DatabaseStore;

#[async_trait]
impl DocumentStore for DatabaseStore {
    async fn persist(&self, document: NewDocument) -> laravel::Result<SiiDte> {
        // Boxed, as each step of it: a debug build would overflow small stacks.
        let result = Box::pin(db::transaction(async |_| {
            let dte = match &document.existing {
                Some(existing) => Box::pin(rewrite(existing.id, &document)).await?,
                None => Box::pin(insert(&document)).await?,
            };

            Box::pin(write_references(&dte, &document)).await?;

            Ok(dte)
        }))
        .await;

        if let Err(error) = &result {
            tracing::error!(
                flow = "dte-persist",
                dte_id = document.existing.as_ref().map(|dte| dte.id),
                %error,
                "DTE persistence failed, rolling back to the pre-persist state."
            );
        }

        result
    }
}

/// Creates the document and its payload.
async fn insert(document: &NewDocument) -> laravel::Result<SiiDte> {
    let totals = &document.totals;
    let dte = create!(SiiDte {
        issuer: document.issuer.clone(),
        receiver: document.receiver.clone(),
        document_type: document.document_type.code() as u8,
        issued_on: Some(document.issued_on),
        metadata: document.metadata.clone().map(Json),
        amount_net: totals.net,
        amount_exempt: totals.exempt,
        amount_taxes: totals.tax,
        amount_total: totals.total,
        taxes: (!totals.taxes.is_empty()).then(|| Json(totals.taxes.clone())),
        iva_common_use: document.iva_common_use,
        status: if document.draft {
            DteStatus::Draft
        } else {
            DteStatus::Pending
        },
    })
    .await?;

    Box::pin(write_payload(dte.id, document)).await?;

    Ok(dte)
}

/// Rewrites a hydrated document under a row lock, keeping its folio.
async fn rewrite(id: i64, document: &NewDocument) -> laravel::Result<SiiDte> {
    let mut dte = SiiDte::query().lock_for_update().find_or_fail(id).await?;

    if document.draft && dte.status != DteStatus::Draft {
        return Err(DteError::NotDraft.into());
    }
    if dte.status.is_terminal_state() {
        return Err(DteError::TerminalStatus.into());
    }
    if let Some(envelope) = dte.sii_dte_envelope_id {
        return Err(DteError::AlreadyInEnvelope { dte: id, envelope }.into());
    }
    if matches!(dte.status, DteStatus::Building | DteStatus::Signing) {
        return Err(DteError::AlreadyProcessing.into());
    }

    let totals = &document.totals;
    let document_type = document.document_type.code() as u8;
    // A folio belongs to one kind of document, so another kind starts without one.
    let (folio, sii_caf_id) = if dte.document_type == document_type {
        (dte.folio, dte.sii_caf_id)
    } else {
        (None, None)
    };
    let status = if dte.status == DteStatus::Draft {
        DteStatus::Draft
    } else {
        DteStatus::Pending
    };

    update!(dte {
        issuer: document.issuer.clone(),
        receiver: document.receiver.clone(),
        document_type,
        folio,
        sii_caf_id,
        issued_on: Some(document.issued_on),
        metadata: document.metadata.clone().map(Json),
        amount_net: totals.net,
        amount_exempt: totals.exempt,
        amount_taxes: totals.tax,
        amount_total: totals.total,
        taxes: (!totals.taxes.is_empty()).then(|| Json(totals.taxes.clone())),
        iva_common_use: document.iva_common_use,
        status,
        repairs: None,
        failure: None,
        acknowledged_at: None,
        accepted_at: None,
        rejected_at: None,
    })
    .await?;

    Box::pin(write_payload(id, document)).await?;

    Ok(dte)
}

/// Writes the blocks of the payload row, creating it when missing, and drops the old XML.
async fn write_payload(dte_id: i64, document: &NewDocument) -> laravel::Result<()> {
    let existing = SiiDtePayload::query()
        .use_write_connection()
        .filter(SiiDtePayload::sii_dte_id.eq(dte_id))
        .first()
        .await?;
    let mut payload = match existing {
        Some(payload) => payload,
        None => create!(SiiDtePayload { sii_dte_id: dte_id }).await?,
    };
    let stored = payload.blocks();
    let mut blocks = document.blocks.clone();

    // No builder fills these, so what the application stored stays.
    blocks.header_other_currency = stored.header_other_currency;
    blocks.subtotals = stored.subtotals;
    blocks.commissions = stored.commissions;
    blocks.emission_georef = stored.emission_georef;
    blocks.timber_handling = stored.timber_handling;

    payload.set_blocks(blocks);
    Box::pin(payload.save_blocks()).await?;

    update!(payload {
        xml: None,
        sii_response: None
    })
    .await?;

    Ok(())
}

/// Replaces the reference rows, linking the ones that point to a document of ours.
async fn write_references(dte: &SiiDte, document: &NewDocument) -> laravel::Result<()> {
    SiiDteReference::query()
        .filter(SiiDteReference::sii_dte_id.eq(dte.id))
        .delete()
        .await?;

    let references = &document.blocks.references.items;
    let folio_of = |folio: &Option<String>| folio.as_deref()?.parse::<u32>().ok();
    let folios: Vec<u32> = references
        .iter()
        .filter(|row| matches!(row.document_type, ReferenceDocumentType::Dte(_)))
        .filter_map(|row| folio_of(&row.folio))
        .collect();
    // One query, so the transaction does not grow with the references.
    let targets = if folios.is_empty() {
        Vec::new()
    } else {
        SiiDte::query()
            .filter(SiiDte::issuer.eq(&document.issuer) & SiiDte::folio.is_in(folios))
            .get()
            .await?
            .into_iter()
            .collect()
    };
    let target = |document_type: DteType, folio: Option<u32>| {
        targets
            .iter()
            .find(|row: &&SiiDte| {
                row.document_type == document_type.code() as u8 && row.folio == folio
            })
            .map(|row| row.id)
    };

    for reference in references {
        let (document_type, target_dte_id) = match reference.document_type {
            ReferenceDocumentType::Dte(kind) => (
                kind.code().to_string(),
                folio_of(&reference.folio).and_then(|folio| target(kind, Some(folio))),
            ),
            ReferenceDocumentType::Other(other) => (other.value().to_owned(), None),
        };

        create!(SiiDteReference {
            sii_dte_id: dte.id,
            target_dte_id,
            document_type,
            folio: reference.folio.clone(),
            date: reference.date,
            reason: reference.reason.clone(),
            reference_code: reference
                .reference_code
                .and_then(|code| u8::try_from(code).ok()),
        })
        .await?;
    }

    Ok(())
}
