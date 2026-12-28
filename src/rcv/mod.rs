//! The purchase and sales register (RCV) and its reconciliation.

mod parse;
mod reconcile;

pub use parse::RcvReader;
pub use reconcile::RcvReport;

use std::io::BufRead;

use laracrust_rut::Rut;

use crate::contracts::IssuerResolver;
use crate::enums::RcvType;
use crate::error::DteError;

/// Reconciles a CSV export of the register with the local documents and dispatches events for
/// what differs. `issuer` defaults to the resolved one. `period` (`YYYY-MM`) bounds the orphan
/// search; without it, it is the month of the oldest row.
///
/// The export is read line by line. ISO-8859-1 and UTF-8 are both accepted.
///
/// # Errors
///
/// Returns [`DteError::Rcv`] for a bad period, a row that can't be read or no issuer, and the
/// failures of reading and of the database. Rows already reconciled stay so: run it again.
pub async fn sync_rcv<R>(
    source: R,
    kind: RcvType,
    issuer: Option<Rut>,
    period: Option<&str>,
) -> laravel::Result<RcvReport>
where
    R: BufRead + Send,
{
    if period.is_some_and(|text| reconcile::month(text).is_none()) {
        return Err(DteError::Rcv(format!(
            "The period [{}] is not a valid YYYY-MM month.",
            period.unwrap_or_default()
        ))
        .into());
    }

    let company = match issuer {
        Some(rut) => rut,
        None => laravel::resolve::<dyn IssuerResolver>()
            .await?
            .issuer(None)
            .await?
            .map(|issuer| issuer.rut)
            .ok_or_else(|| {
                DteError::Rcv("There is no issuer to be resolved and sync RCV.".to_owned())
            })?,
    };
    let records = RcvReader::new(source, kind, company.clone())?;

    reconcile::run(records, kind, &company, period).await
}
