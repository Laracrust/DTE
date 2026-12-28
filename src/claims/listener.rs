use laravel::mail;

use crate::config::DteConfig;
use crate::events::InboundDteAcknowledged;
use crate::mail::RespuestaDteMail;
use crate::mailbox::RutEmailResolver;
use crate::models::SiiInterchangeLog;

/// Queues the receipt to the issuer's interchange address, else to the address that sent the
/// document, unless `dte.dim.auto_email_receipts` is off.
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

    // The From of the incoming mail is whatever its sender wrote: the registered address wins.
    let address = match RutEmailResolver.resolve(&event.document.issuer).await? {
        Some(address) => address,
        None => match sender(event.document.sii_interchange_log_id).await? {
            Some(address) => address,
            None => return Ok(()),
        },
    };

    let message = RespuestaDteMail {
        receipt_xml: event.receipt_xml.clone(),
    };

    match &dim.mailer {
        Some(name) => {
            mail::mailer(name.clone())
                .to(&address)
                .queue(message)
                .await?;
        }
        None => {
            mail::to(&address).queue(message).await?;
        }
    }

    Ok(())
}

/// The address the email of the log came from, if any.
async fn sender(log_id: Option<i64>) -> laravel::Result<Option<String>> {
    let Some(log_id) = log_id else {
        return Ok(None);
    };
    let log = SiiInterchangeLog::query()
        .use_write_connection()
        .filter(SiiInterchangeLog::id.eq(log_id))
        .first()
        .await?;

    Ok(log
        .map(|log| log.sender)
        .filter(|sender| !sender.trim().is_empty()))
}
