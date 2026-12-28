//! Asks SII what became of one document.

use laravel::db::Json;
use laravel::model::update;
use laravel::queue::{Queueable, job};

use super::off_task;

use crate::enums::DteStatus;
use crate::events::{DteAccepted, DteRejected};
use crate::gateways::{BoletaRestGateway, SoapGateway};
use crate::models::{SiiDte, SiiDtePayload};

/// `ESTADO` codes with which SII refuses a document.
const REJECTED: [&str; 11] = [
    "DNK", "FAU", "FNA", "FAN", "EMP", "TMD", "TMC", "MMD", "MMC", "AND", "ANC",
];

/// Queries the status of a document and marks it accepted or rejected.
#[derive(Queueable)]
pub struct PollDte {
    /// Key of the document.
    pub dte_id: i64,
}

#[job(
    tries = 5,
    backoff = [30.seconds(), 60.seconds(), 2.minutes(), 5.minutes(), 10.minutes()],
    timeout = 2.minutes()
)]
impl PollDte {
    async fn handle(self) -> laravel::Result<()> {
        let dte = SiiDte::query()
            .use_write_connection()
            .find_or_fail(self.dte_id)
            .await?;

        if dte.status.is_terminal_state() {
            return Ok(());
        }

        poll(dte).await.inspect_err(|error| {
            tracing::error!(dte_id = self.dte_id, %error, "Failed to poll DTE status.");
        })
    }
}

/// Asks the gateway of the document's family and acts on the answer.
async fn poll(mut dte: SiiDte) -> laravel::Result<()> {
    let mut repairs = dte.repairs.clone();
    let receipt = dte.dte_type()?.is_receipt();
    // Whether accepted, `None` while SII has no verdict.
    let (verdict, raw) = if receipt {
        let queried = dte.clone();
        let status =
            off_task(move || async move { BoletaRestGateway.document_status(&queried).await })
                .await?;
        let verdict = match status["estado"].as_str() {
            Some("DOK") => Some(true),
            Some("RCH") => Some(false),
            Some(code) if REJECTED.contains(&code) => Some(false),
            _ => None,
        };
        let raw = status.to_string();

        // SII's JSON is what a decided document keeps as repairs; XML answers have none, as in
        // PHP.
        if verdict.is_some() {
            repairs = Some(Json(status));
        }

        (verdict, raw)
    } else {
        let queried = dte.clone();
        let xml =
            off_task(move || async move { SoapGateway.document_status(&queried).await }).await?;
        let has = |code: &str| xml.contains(&format!("<ESTADO>{code}</ESTADO>"));
        let verdict = if has("DOK") {
            Some(true)
        } else if REJECTED.iter().any(|code| has(code))
            || xml.contains("<ERR_CODE>")
            || xml.contains("<ESTADO>-")
        {
            Some(false)
        } else {
            None
        };

        (verdict, xml)
    };

    if let Some(mut payload) = SiiDtePayload::query()
        .use_write_connection()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first()
        .await?
    {
        update!(payload {
            sii_response: Some(raw.clone())
        })
        .await?;
    }

    let now = laravel::now().timestamp();

    match verdict {
        Some(true) => {
            update!(dte {
                repairs,
                status: DteStatus::Accepted,
                accepted_at: Some(now),
            })
            .await?;
            DteAccepted { dte }.dispatch().await?;
        }
        Some(false) => {
            update!(dte {
                repairs,
                status: DteStatus::Rejected,
                rejected_at: Some(now),
            })
            .await?;
            DteRejected { dte }.dispatch().await?;
        }
        None => {
            tracing::warn!(dte_id = dte.id, %raw, "Unknown or non-terminal SII DTE status received.");
        }
    }

    Ok(())
}
