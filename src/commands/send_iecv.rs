//! `dte:send-iecv`: files the book of a month.

use laracrust_rut::Rut;
use laravel::console::Console;
use laravel::console::clap;
use laravel::time::ToSpan;
use laravel::time::civil::Date;

use crate::enums::{DteStatus, DteType, IecvType};
use crate::iecv::{IecvBook, IecvPurchaseData};
use crate::models::SiiDte;

/// Assemble an IECV book from a tax period, sign it, and send it to the SII.
#[derive(clap::Parser)]
#[command(name = "dte:send-iecv")]
pub struct SendIecvCommand {
    /// Tax period in AAAA-MM format (defaults to last month)
    #[arg(long)]
    period: Option<String>,
    /// Book operation, "sales" or "purchases"
    #[arg(long = "type", default_value = "sales")]
    kind: String,
    /// RUT of the company filing the book
    #[arg(long)]
    issuer: Option<String>,
    /// RUT of the user sending the book (defaults to issuer)
    #[arg(long)]
    sender: Option<String>,
}

#[laravel::console::command]
impl SendIecvCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let period = match self.period.filter(|period| !period.is_empty()) {
            Some(period) => period,
            None => crate::caf::today()?
                .first_of_month()
                .saturating_sub(1.day())
                .strftime("%Y-%m")
                .to_string(),
        };
        let issuer = match &self.issuer {
            Some(text) => Some(Rut::parse(text)?),
            None => SiiDte::query()
                .order_by(SiiDte::id.desc())
                .first()
                .await?
                .map(|dte| dte.issuer),
        };
        let Some(issuer) = issuer else {
            console
                .error("No issuer RUT could be resolved. Pass --issuer or store at least one DTE.");

            return Ok(1);
        };
        let sender = match &self.sender {
            Some(text) => Rut::parse(text)?,
            None => issuer.clone(),
        };
        let kind = match self.kind.to_lowercase().as_str() {
            "purchases" | "purchase" | "compra" => IecvType::Purchases,
            _ => IecvType::Sales,
        };
        let dtes = documents(&issuer, &period, kind).await?;

        if dtes.is_empty() {
            console.error(format!("No documents found to file for period [{period}]."));

            return Ok(1);
        }

        let book = IecvBook::new(issuer, period).sender(sender);
        let book = match kind {
            IecvType::Sales => book.send_sales(&dtes).await?,
            IecvType::Purchases => book.send_purchases(&purchase_entries(&dtes)).await?,
        };

        console.info(format!(
            "Book [{}] ({} {}) sent with Track ID: {}",
            book.id,
            book.kind.value(),
            book.period,
            book.track_id.unwrap_or_default()
        ));

        Ok(0)
    }
}

/// The sent or accepted documents of `issuer` for a book of `kind`, dated within the month, oldest
/// first: purchase invoices (type 46) go in the purchases book, the rest in the sales one.
///
/// PHP takes those of every company, files them all as the first one's, and puts the sales in
/// both books.
async fn documents(issuer: &Rut, period: &str, kind: IecvType) -> laravel::Result<Vec<SiiDte>> {
    let start: Date = format!("{period}-01").parse()?;
    let bought = SiiDte::where_document_type(DteType::PurchaseInvoice);
    let of_book = match kind {
        IecvType::Purchases => bought,
        IecvType::Sales => !bought,
    };
    let found = SiiDte::query()
        .filter(
            SiiDte::issuer.eq(issuer)
                & SiiDte::folio.is_not_null()
                & SiiDte::status.is_in([DteStatus::Accepted, DteStatus::Sent])
                & SiiDte::issued_on.between(start, start.last_of_month())
                & of_book,
        )
        .order_by(SiiDte::issued_on.asc())
        .order_by(SiiDte::id.asc())
        .get()
        .await?;

    Ok(found.to_vec())
}

/// The documents as entries of a purchases book.
fn purchase_entries(dtes: &[SiiDte]) -> Vec<IecvPurchaseData> {
    dtes.iter()
        .filter_map(|dte| {
            let (folio, issued_on) = (dte.folio?, dte.issued_on?);
            let mut entry = IecvPurchaseData::new(
                u32::from(dte.document_type),
                u64::from(folio),
                issued_on,
                // The counterpart of a purchase invoice is the supplier it is made out to.
                dte.receiver.clone(),
            );
            entry.amount_net = dte.amount_net;
            entry.amount_exempt = dte.amount_exempt;
            entry.iva_common_use = dte.iva_common_use;

            Some(entry)
        })
        .collect()
}
