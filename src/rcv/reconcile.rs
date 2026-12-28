//! Compares the register with the local documents, then looks for those SII does not list.

use std::collections::HashSet;

use laracrust_rut::Rut;
use laravel::model::{create, update};
use laravel::time::civil::Date;
use laravel::time::{Timestamp, ToSpan};

use crate::data::RcvRecord;
use crate::enums::{DteStatus, InboundDteStatus, RcvType};
use crate::error::DteError;
use crate::events::{DteAltered, DteOrphaned, DteUnregistered, TrackedDocument};
use crate::models::{SiiDte, SiiInboundDocument, SiiInboundDocumentPayload};

/// What a reconciliation found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RcvReport {
    /// Rows that agree with a local document.
    pub matched: u64,
    /// Rows without a local document.
    pub phantoms: u64,
    /// Rows that disagree with their document.
    pub discrepancies: u64,
    /// Local documents the register does not list.
    pub orphans: u64,
    /// Missing documents that can't be recorded.
    pub skipped: u64,
}

/// The first day of a `YYYY-MM` month.
pub(super) fn month(period: &str) -> Option<Date> {
    let (year, month) = period.split_once('-')?;

    if year.len() != 4 || month.len() != 2 {
        return None;
    }

    Date::new(year.parse().ok()?, month.parse().ok()?, 1).ok()
}

pub(super) async fn run(
    records: impl Iterator<Item = Result<RcvRecord, DteError>> + Send,
    kind: RcvType,
    company: &Rut,
    period: Option<&str>,
) -> laravel::Result<RcvReport> {
    let mut report = RcvReport::default();
    let mut matched = HashSet::new();
    let mut oldest: Option<Date> = None;

    for record in records {
        let record = record?;
        oldest = [oldest, record.issued_on].into_iter().flatten().min();

        match kind {
            RcvType::Purchases => inbound(record, company, &mut report, &mut matched).await?,
            RcvType::Sales => outbound(record, company, &mut report, &mut matched).await?,
        }
    }

    // Without a period there is no scope: a partial or empty export never orphans anything.
    let start = period
        .and_then(month)
        .or_else(|| oldest.map(Date::first_of_month));

    if let Some(start) = start {
        orphans(start, kind, company, &matched, &mut report).await?;
    }

    Ok(report)
}

/// Reports a disagreement.
async fn altered(
    model: TrackedDocument,
    record: RcvRecord,
    report: &mut RcvReport,
) -> laravel::Result<()> {
    report.discrepancies += 1;

    DteAltered { model, record }.dispatch().await
}

async fn inbound(
    record: RcvRecord,
    company: &Rut,
    report: &mut RcvReport,
    matched: &mut HashSet<i64>,
) -> laravel::Result<()> {
    let Ok(folio) = u32::try_from(record.folio) else {
        report.skipped += 1;
        return Ok(());
    };
    let model = SiiInboundDocument::query()
        .use_write_connection()
        .filter(
            SiiInboundDocument::issuer.eq(&record.issuer)
                & SiiInboundDocument::receiver.eq(company)
                & SiiInboundDocument::where_document_type(record.document_type)
                & SiiInboundDocument::folio.eq(folio),
        )
        .first()
        .await?;

    // A row SII denied came from an email anyone could write: it never hides the registered one.
    let forged = |model: &SiiInboundDocument| model.status == InboundDteStatus::Forged;

    if let Some(model) = model.as_ref().filter(|model| !forged(model)).cloned() {
        // The "Fecha Acuse" column is SII's knowledge, not our decision: no state is written.
        if model.amount_total != record.amount_total {
            return altered(TrackedDocument::Received(Box::new(model)), record, report).await;
        }

        matched.insert(model.id);
        report.matched += 1;

        return Ok(());
    }

    // The claim registry only takes some kinds, and a row without any date can't be bounded to a
    // period; neither is recorded.
    let issued_on = record.issued_on.or(record.received_on);
    let Some(issued_on) = issued_on.filter(|_| record.document_type.is_claimable()) else {
        report.skipped += 1;
        return Ok(());
    };
    let received_at = match record.received_on {
        Some(date) => Some(midnight(date)?),
        None => None,
    };

    match model {
        Some(mut planted) => {
            update!(SiiInboundDocumentPayload::query()
                .filter(SiiInboundDocumentPayload::sii_inbound_document_id.eq(planted.id))
            {
                xml: None::<String>,
            })
            .await?;
            update!(planted {
                sii_interchange_log_id: None::<i64>,
                issued_on,
                amount_total: record.amount_total,
                status: InboundDteStatus::PhantomPending,
                received_at,
                validated_at: None::<Timestamp>,
            })
            .await?;
        }
        None => {
            create!(SiiInboundDocument {
                issuer: record.issuer,
                receiver: record.receiver,
                document_type: record.document_type.code() as u8,
                folio,
                issued_on,
                amount_total: record.amount_total,
                status: InboundDteStatus::PhantomPending,
                received_at,
            })
            .await?;
        }
    }
    report.phantoms += 1;

    Ok(())
}

/// The start of a day in Chile.
fn midnight(date: Date) -> laravel::Result<Timestamp> {
    Ok(date.in_tz("America/Santiago")?.timestamp())
}

async fn outbound(
    record: RcvRecord,
    company: &Rut,
    report: &mut RcvReport,
    matched: &mut HashSet<i64>,
) -> laravel::Result<()> {
    let model = match u32::try_from(record.folio) {
        Ok(folio) => {
            SiiDte::query()
                .use_write_connection()
                .filter(
                    SiiDte::issuer.eq(company)
                        & SiiDte::receiver.eq(&record.receiver)
                        & SiiDte::document_type.eq(record.document_type.code() as u8)
                        & SiiDte::folio.eq(folio),
                )
                .first()
                .await?
        }
        Err(_) => None,
    };
    let Some(mut model) = model else {
        report.phantoms += 1;
        return DteUnregistered { record }.dispatch().await;
    };

    match model.status {
        _ if model.amount_total != record.amount_total => {
            return altered(TrackedDocument::Issued(Box::new(model)), record, report).await;
        }
        // Only a document already sent may be confirmed.
        DteStatus::Sent => {
            update!(model {
                status: DteStatus::Accepted
            })
            .await?;
        }
        DteStatus::Accepted => {}
        // A never sent document on the register is a folio collision.
        _ => return altered(TrackedDocument::Issued(Box::new(model)), record, report).await,
    }

    matched.insert(model.id);
    report.matched += 1;

    Ok(())
}

/// Reports the documents of the month that the export lacked, once SII's window to add them,
/// the 10th of the next month, is over.
async fn orphans(
    start: Date,
    kind: RcvType,
    company: &Rut,
    matched: &HashSet<i64>,
    report: &mut RcvReport,
) -> laravel::Result<()> {
    let end = start.last_of_month();
    let gate = start.saturating_add(1.month()).saturating_add(9.days());
    let today = laravel::now().timestamp().in_tz("America/Santiago")?.date();

    if today <= gate {
        return Ok(());
    }

    let missing: Vec<TrackedDocument> = match kind {
        RcvType::Sales => SiiDte::query()
            .use_write_connection()
            .filter(
                SiiDte::issuer.eq(company)
                    & SiiDte::status.eq(DteStatus::Sent)
                    & SiiDte::issued_on.between(start, end),
            )
            .get()
            .await?
            .into_iter()
            .filter(|document: &SiiDte| !matched.contains(&document.id))
            .map(|document| TrackedDocument::Issued(Box::new(document)))
            .collect(),
        RcvType::Purchases => {
            let from = midnight(start)?;
            let until = midnight(end.saturating_add(1.day()))?;
            // The reception date, else the issue date, places a document in a period.
            let received = SiiInboundDocument::received_at.ge(from)
                & SiiInboundDocument::received_at.lt(until);
            let issued = SiiInboundDocument::received_at.is_null()
                & SiiInboundDocument::issued_on.between(start, end);

            SiiInboundDocument::query()
                .use_write_connection()
                .filter(
                    SiiInboundDocument::receiver.eq(company)
                        & SiiInboundDocument::status.ne(InboundDteStatus::PhantomPending)
                        & SiiInboundDocument::status.ne(InboundDteStatus::Forged),
                )
                .filter(received | issued)
                .get()
                .await?
                .into_iter()
                .filter(|document: &SiiInboundDocument| !matched.contains(&document.id))
                .map(|document| TrackedDocument::Received(Box::new(document)))
                .collect()
        }
    };

    for model in missing {
        report.orphans += 1;
        DteOrphaned { model }.dispatch().await?;
    }

    Ok(())
}
