//! Signing a book and filing it at SII.

use laracrust_rut::Rut;
use laravel::model::{create, update};
use laravel::time::civil::Date;

use super::IecvBook;
use super::xml::{Cover, IecvPurchaseData, SalesLine, purchases, sales};
use crate::config::DteConfig;
use crate::contracts::{CertificateResolver, IssuerResolver, SenderResolver};
use crate::encoding::format_sii_timestamp;
use crate::enums::{DteType, IecvStatus, IecvType};
use crate::error::DteError;
use crate::events::IecvSent;
use crate::gateways::IecvGateway;
use crate::jobs::PollIecvTrackIdJob;
use crate::models::{SiiDte, SiiDtePayload, SiiIecv};
use crate::xml::{XmlDocument, XsdValidator, sign};

/// Statuses that close a period: a book on its way, or one SII accepted.
const CLOSED: [IecvStatus; 6] = [
    IecvStatus::Pending,
    IecvStatus::Building,
    IecvStatus::Signing,
    IecvStatus::Sending,
    IecvStatus::Uploaded,
    IecvStatus::Accepted,
];

/// The values of the cover, once the defaults are known.
struct Header {
    sender: Rut,
    resolution_date: Date,
    resolution_number: u32,
}

impl IecvBook {
    /// The signed sales book of `dtes`, as text whose declaration says ISO-8859-1. Nothing is
    /// stored nor sent.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidInput`] for a bad period, no documents, a document of another
    /// company or one without folio or date; [`DteError::SchemaViolation`] when the book breaks
    /// its schema; and [`DteError::MissingIssuer`], [`DteError::MissingSender`] or
    /// [`DteError::Certificate`] when those can't be resolved.
    pub async fn sales_xml(&self, dtes: &[SiiDte]) -> laravel::Result<String> {
        self.check_period()?;
        let header = self.header().await?;

        self.write_sales(&header, dtes).await
    }

    /// The signed purchases book of `entries`. Nothing is stored nor sent.
    ///
    /// # Errors
    ///
    /// Those of [`sales_xml`](Self::sales_xml).
    pub async fn purchases_xml(&self, entries: &[IecvPurchaseData]) -> laravel::Result<String> {
        self.check_period()?;
        let header = self.header().await?;

        self.write_purchases(&header, entries).await
    }

    /// Files the sales book of `dtes`: stores it, signs it, uploads it, links the documents and
    /// queues the status poll.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::BookFiled`] when the period is closed or a document is in a book SII
    /// ruled on, the errors of [`sales_xml`](Self::sales_xml) and of the upload, which leave the
    /// book `failed`.
    pub async fn send_sales(&self, dtes: &[SiiDte]) -> laravel::Result<SiiIecv> {
        self.check_period()?;
        refuse_booked(dtes).await?;
        self.refuse_closed_period(IecvType::Sales).await?;

        let header = self.header().await?;
        let book = self.store(IecvType::Sales, &header).await?;
        let xml = self.write_sales(&header, dtes).await;

        file(book, xml, dtes.iter().map(|dte| dte.id).collect()).await
    }

    /// Files the purchases book of `entries`; the company's own purchase invoices among them are
    /// linked to it.
    ///
    /// # Errors
    ///
    /// Those of [`send_sales`](Self::send_sales).
    pub async fn send_purchases(&self, entries: &[IecvPurchaseData]) -> laravel::Result<SiiIecv> {
        self.check_period()?;
        self.refuse_closed_period(IecvType::Purchases).await?;

        let header = self.header().await?;
        let book = self.store(IecvType::Purchases, &header).await?;
        let xml = self.write_purchases(&header, entries).await;
        let linked = match &xml {
            Ok(_) => self.documents_for(entries).await,
            Err(_) => Ok(Vec::new()),
        };
        // A failure here must still close the book as `failed`, so the period stays open.
        let (xml, linked) = match linked {
            Ok(linked) => (xml, linked),
            Err(error) => (Err(error), Vec::new()),
        };

        file(book, xml, linked).await
    }

    /// Writes, validates and signs the sales book.
    async fn write_sales(&self, header: &Header, dtes: &[SiiDte]) -> laravel::Result<String> {
        if dtes.is_empty() {
            return Err(invalid("A book needs at least one document.").into());
        }

        let mut lines = Vec::with_capacity(dtes.len());

        for dte in dtes {
            if dte.issuer != self.issuer {
                return Err(invalid("Every document of a book must be of its issuer.").into());
            }
            let (Some(folio), Some(issued_on)) = (dte.folio, dte.issued_on) else {
                return Err(invalid("Every document of a book needs a folio and a date.").into());
            };

            lines.push(SalesLine {
                dte,
                folio,
                issued_on,
                taxes: tax_rates(dte).await?,
            });
        }

        let xml = sales(
            &self.cover(header),
            &lines,
            iva_rate()?,
            self.common_iva_factor,
            &moment()?,
        );

        self.sign(&xml).await
    }

    /// Writes, validates and signs the purchases book.
    async fn write_purchases(
        &self,
        header: &Header,
        entries: &[IecvPurchaseData],
    ) -> laravel::Result<String> {
        let xml = purchases(
            &self.cover(header),
            entries,
            iva_rate()?,
            self.common_iva_factor,
            &moment()?,
        );

        self.sign(&xml).await
    }

    fn cover<'a>(&'a self, header: &'a Header) -> Cover<'a> {
        Cover {
            issuer: &self.issuer,
            sender: &header.sender,
            period: &self.period,
            resolution_date: header.resolution_date,
            resolution_number: header.resolution_number,
        }
    }

    /// Validates the unsigned book, as PHP does, then signs `EnvioLibro`.
    ///
    /// The bundled schema has no `Signature` element, so it can't validate the signed book.
    async fn sign(&self, xml: &str) -> laravel::Result<String> {
        let certificate = laravel::resolve::<dyn CertificateResolver>()
            .await?
            .certificate(self.issuer.clone())
            .await?
            .ok_or_else(|| {
                DteError::Certificate(format!("No certificate was found for [{}].", self.issuer))
            })?;
        let mut document = XmlDocument::parse(xml)?;

        laravel::resolve::<XsdValidator>()
            .await?
            .validate(&document, "LibroCV_v10.xsd")?;

        let envelope = *document.find_by_name("EnvioLibro").first().ok_or_else(|| {
            DteError::InvalidXml("Unable to find EnvioLibro in IECV XML.".to_owned())
        })?;
        let id = document
            .attribute(envelope, "ID")
            .unwrap_or_default()
            .to_owned();

        sign(&mut document, &id, &certificate)?;

        Ok(document.to_xml())
    }

    /// Refuses a period that is not a month written `YYYY-MM`.
    fn check_period(&self) -> Result<(), DteError> {
        self.first_day().map(|_| ())
    }

    fn first_day(&self) -> Result<Date, DteError> {
        format!("{}-01", self.period)
            .parse()
            .ok()
            .filter(|_| self.period.len() == 7)
            .ok_or_else(|| invalid("The period must be a month written YYYY-MM."))
    }

    /// Fills the sender and resolution the caller left out.
    async fn header(&self) -> laravel::Result<Header> {
        let sender = match &self.sender {
            Some(sender) => sender.clone(),
            None => laravel::resolve::<dyn SenderResolver>()
                .await?
                .sender(self.issuer.clone())
                .await?
                .ok_or(DteError::MissingSender)?,
        };
        let (resolution_date, resolution_number) =
            match (self.resolution_date, self.resolution_number) {
                (Some(date), Some(number)) => (date, number),
                (date, number) => {
                    let issuer = laravel::resolve::<dyn IssuerResolver>()
                        .await?
                        .issuer(Some(self.issuer.clone()))
                        .await?
                        .ok_or(DteError::MissingIssuer)?;
                    let date = match date {
                        Some(date) => date,
                        None => issuer
                            .resolution_date
                            .parse()
                            .map_err(|_| invalid("The issuer has no valid SII resolution date."))?,
                    };

                    (date, number.unwrap_or(issuer.resolution_number))
                }
            };

        Ok(Header {
            sender,
            resolution_date,
            resolution_number,
        })
    }

    /// Refuses a period with a book on its way or accepted.
    async fn refuse_closed_period(&self, kind: IecvType) -> laravel::Result<()> {
        let book = SiiIecv::query()
            .use_write_connection()
            .filter(
                SiiIecv::issuer.eq(&self.issuer)
                    & SiiIecv::kind.eq(kind)
                    & SiiIecv::period.eq(self.period.as_str())
                    & SiiIecv::status.is_in(CLOSED),
            )
            .first()
            .await?;

        match book {
            None => Ok(()),
            Some(book) => Err(DteError::BookFiled(format!(
                "The period [{}] for issuer [{}] is already filed in book [{}] ({}).",
                self.period,
                self.issuer.format_basic(),
                book.id,
                book.status.value(),
            ))
            .into()),
        }
    }

    /// Records the book before any external work.
    ///
    /// A unique index refuses a second book in flight for the same period.
    async fn store(&self, kind: IecvType, header: &Header) -> laravel::Result<SiiIecv> {
        create!(SiiIecv {
            issuer: self.issuer.clone(),
            sender: header.sender.clone(),
            kind,
            period: self.period.clone(),
            resolution_date: header.resolution_date,
            resolution_number: header.resolution_number,
            status: IecvStatus::Building,
        })
        .await
    }

    /// Keys of the company's own purchase invoices (type 46) of the month that an entry names by
    /// folio and date. Every other stored document is a sale of its issuer: linking it would keep
    /// it out of the sales book.
    async fn documents_for(&self, entries: &[IecvPurchaseData]) -> laravel::Result<Vec<i64>> {
        let start = self.first_day()?;
        let code = DteType::PurchaseInvoice.code();
        let documents = SiiDte::query()
            .filter(
                SiiDte::issuer.eq(&self.issuer)
                    & SiiDte::where_document_type(DteType::PurchaseInvoice)
                    & SiiDte::issued_on.between(start, start.last_of_month()),
            )
            .get()
            .await?;

        Ok(documents
            .iter()
            .filter(|dte| {
                entries.iter().any(|entry| {
                    entry.document_type == code
                        && dte.folio.map(u64::from) == Some(entry.folio)
                        && Some(entry.issued_on) == dte.issued_on
                })
            })
            .map(|dte| dte.id)
            .collect())
    }
}

/// An input error with `message`.
fn invalid(message: &str) -> DteError {
    DteError::InvalidInput(message.to_owned())
}

/// The configured IVA rate.
fn iva_rate() -> Result<u32, DteError> {
    laravel::config().section::<DteConfig>().iva_rate()
}

/// Now in Santiago, as SII writes moments.
fn moment() -> laravel::Result<String> {
    let local = laravel::now().timestamp().in_tz("America/Santiago")?;

    Ok(format_sii_timestamp(local.datetime()))
}

/// Code, amount and rate of each additional tax of `dte`.
///
/// The ledger stores no rate: it is the amount over the lines that carry the tax, or over the net
/// amount when the document has no such lines.
async fn tax_rates(dte: &SiiDte) -> laravel::Result<Vec<(u32, i64, f64)>> {
    let Some(taxes) = dte.taxes.as_ref().filter(|taxes| !taxes.0.is_empty()) else {
        return Ok(Vec::new());
    };
    let payload = SiiDtePayload::query()
        .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
        .first()
        .await?;
    let items = payload.map(|payload| payload.blocks().detail_items.items);

    Ok(taxes
        .0
        .iter()
        .map(|(code, amount)| {
            let lines: i64 = items
                .iter()
                .flatten()
                .filter(|item| item.taxes.iter().any(|(known, _)| known == code))
                .map(|item| item.calculate_amount())
                .sum();
            let base = if lines > 0 { lines } else { dte.amount_net };
            let rate = if base > 0 {
                (amount as f64 * 10_000.0 / base as f64).round() / 100.0
            } else {
                0.0
            };

            (code, amount, rate)
        })
        .collect())
}

/// Refuses documents already in a book SII ruled on, or that failed.
async fn refuse_booked(dtes: &[SiiDte]) -> laravel::Result<()> {
    let ids: Vec<i64> = dtes.iter().filter_map(|dte| dte.sii_iecv_id).collect();

    if ids.is_empty() {
        return Ok(());
    }

    let books = SiiIecv::query()
        .use_write_connection()
        .filter(SiiIecv::id.is_in(ids))
        .get()
        .await?;

    for dte in dtes {
        let terminal = books
            .iter()
            .find(|book| Some(book.id) == dte.sii_iecv_id && book.status.is_terminal_state());

        if let Some(book) = terminal {
            return Err(DteError::BookFiled(format!(
                "The DTE [{}] folio [{}] was already sent to the SII in book [{}] ({} {}) and \
                 cannot be filed again.",
                dte.id,
                dte.folio.unwrap_or_default(),
                book.id,
                book.kind.value(),
                book.period,
            ))
            .into());
        }
    }

    Ok(())
}

/// Stores the signed XML, uploads it once, links `documents` and queues the poll.
///
/// Any failure before SII gave a track id leaves the book `failed`, so the period stays open.
async fn file(
    mut book: SiiIecv,
    xml: laravel::Result<String>,
    documents: Vec<i64>,
) -> laravel::Result<SiiIecv> {
    let uploaded = async {
        let xml = xml?;

        update!(book {
            xml: Some(xml.clone()),
            status: IecvStatus::Signing
        })
        .await?;
        book.transition_to(IecvStatus::Sending).await?;

        let (issuer, sender) = (book.issuer.clone(), book.sender.clone());

        IecvGateway.upload(&issuer, &sender, &xml).await
    }
    .await;
    let track_id = match uploaded {
        Ok(track_id) => track_id,
        Err(error) => {
            update!(book {
                status: IecvStatus::Failed
            })
            .await?;

            return Err(error);
        }
    };
    let now = laravel::now().timestamp();

    update!(book {
        track_id: Some(track_id),
        status: IecvStatus::Uploaded,
        poll_at: Some(now),
        uploaded_at: Some(now),
    })
    .await?;

    if !documents.is_empty() {
        update!(SiiDte::query().filter(SiiDte::id.is_in(documents)) {
            sii_iecv_id: Some(book.id),
        })
        .await?;
    }

    PollIecvTrackIdJob::queue(book.id, 0).await?;

    IecvSent { book: book.clone() }.dispatch().await?;

    Ok(book)
}
