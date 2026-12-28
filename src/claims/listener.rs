use laravel::mail;

use crate::config::DteConfig;
use crate::events::InboundDteAcknowledged;
use crate::mail::RespuestaDteMail;
use crate::models::SiiInterchangeLog;

/// Queues the receipt to the address that sent the document, unless
/// `dte.dim.auto_email_receipts` is off.
///
/// # Errors
///
/// Returns the failures of reading the email and of queueing.
pub(crate) async fn email_receipt(event: &InboundDteAcknowledged) -> laravel::Result<()> {
    let config = laravel::config();
    let dim = &config.section::<DteConfig>().dim;

    if !dim.auto_email_receipts {
        return Ok(());
    }

    let Some(log_id) = event.document.sii_interchange_log_id else {
        return Ok(());
    };
    let Some(log) = SiiInterchangeLog::query()
        .use_write_connection()
        .filter(SiiInterchangeLog::id.eq(log_id))
        .first()
        .await?
    else {
        return Ok(());
    };

    if log.sender.trim().is_empty() {
        return Ok(());
    }

    let message = RespuestaDteMail {
        receipt_xml: event.receipt_xml.clone(),
    };

    match &dim.mailer {
        Some(name) => {
            mail::mailer(name.clone())
                .to(&log.sender)
                .queue(message)
                .await?;
        }
        None => {
            mail::to(&log.sender).queue(message).await?;
        }
    }

    Ok(())
}
