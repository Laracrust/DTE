//! The kinds of document and the methods only some of their builders have.

use laracrust_rut::Rut;
use laravel::time::civil::{Date, DateTime};

use super::DocumentBuilder;
use crate::data::{PaymentTermData, ReferenceData, ReferenceDocumentType};
use crate::enums::DteType;
use crate::models::SiiDte;

/// What a [`DocumentBuilder`] builds.
pub trait DocumentKind: Send + Sync + 'static {
    /// The SII type; an exempt invoice is the [`Invoice`] kind marked exempt.
    const TYPE: DteType;
}

/// Credit and debit notes, which correct another document.
pub trait NoteKind: DocumentKind {}

/// Declares a kind, its builder alias and nothing else.
macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident, $builder:ident, $type:ident;)+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy)]
            pub struct $kind;

            impl DocumentKind for $kind {
                const TYPE: DteType = DteType::$type;
            }

            $(#[$doc])*
            pub type $builder = DocumentBuilder<$kind>;
        )+
    };
}

kinds! {
    /// Electronic invoice, type 33, or 34 when exempt.
    Invoice, InvoiceBuilder, Invoice;
    /// Electronic receipt (boleta), type 39. Prices include IVA.
    Receipt, ReceiptBuilder, Receipt;
    /// Credit note, type 61.
    CreditNote, CreditNoteBuilder, CreditNote;
    /// Debit note, type 56.
    DebitNote, DebitNoteBuilder, DebitNote;
    /// Dispatch guide, type 52.
    DispatchGuide, DispatchGuideBuilder, DispatchGuide;
    /// Invoice liquidation, type 43.
    InvoiceLiquidation, InvoiceLiquidationBuilder, InvoiceLiquidation;
    /// Purchase invoice, type 46.
    PurchaseInvoice, PurchaseInvoiceBuilder, PurchaseInvoice;
}

impl NoteKind for CreditNote {}
impl NoteKind for DebitNote {}

impl DocumentBuilder<Invoice> {
    /// Makes it an exempt invoice (type 34); `amount` replaces the sum of the items.
    #[must_use]
    pub fn mark_as_tax_exempt(mut self, amount: Option<i64>) -> Self {
        self.tax_exempt = true;
        self.exempt_override = amount;
        self
    }

    /// Same as [`mark_as_tax_exempt`](Self::mark_as_tax_exempt).
    #[must_use]
    pub fn as_exempt(self, amount: Option<i64>) -> Self {
        self.mark_as_tax_exempt(amount)
    }

    /// Whether it is marked exempt.
    #[must_use]
    pub fn is_tax_exempt(&self) -> bool {
        self.tax_exempt
    }

    /// The exempt amount that replaces the sum of the items.
    #[must_use]
    pub fn exempt_amount_override(&self) -> Option<i64> {
        self.exempt_override
    }

    /// Sets how and until when it is paid.
    #[must_use]
    pub fn add_payment_term(mut self, term: PaymentTermData) -> Self {
        self.payment = Some(term);
        self
    }
}

/// The document a note corrects.
///
/// Built from a stored [`SiiDte`], or from `(type, folio, date)`.
#[derive(Debug, Clone)]
pub struct CorrectionTarget {
    document_type: Option<ReferenceDocumentType>,
    folio: String,
    date: Option<Date>,
}

impl<T: Into<ReferenceDocumentType>, F: ToString> From<(T, F, Date)> for CorrectionTarget {
    /// Corrects the document of this type, folio and date.
    fn from((document_type, folio, date): (T, F, Date)) -> Self {
        Self {
            document_type: Some(document_type.into()),
            folio: folio.to_string(),
            date: Some(date),
        }
    }
}

impl From<&SiiDte> for CorrectionTarget {
    /// Corrects a stored document, dated today in Santiago when it has no issue date.
    fn from(dte: &SiiDte) -> Self {
        Self {
            document_type: dte.dte_type().ok().map(Into::into),
            folio: dte.folio.map(|folio| folio.to_string()).unwrap_or_default(),
            date: dte.issued_on,
        }
    }
}

impl<K: NoteKind> DocumentBuilder<K> {
    /// Corrects amounts of the target (`CodRef` 3); the reason defaults to "Corrige montos".
    #[must_use]
    pub fn modify<'a>(
        self,
        target: impl Into<CorrectionTarget>,
        reason: impl Into<Option<&'a str>>,
    ) -> Self {
        self.correct(target.into(), reason.into().unwrap_or("Corrige montos"), 3)
    }

    /// Annuls the target (`CodRef` 1); the reason defaults to "Anula documento".
    #[must_use]
    pub fn annul<'a>(
        self,
        target: impl Into<CorrectionTarget>,
        reason: impl Into<Option<&'a str>>,
    ) -> Self {
        self.correct(target.into(), reason.into().unwrap_or("Anula documento"), 1)
    }

    /// Corrects text of the target (`CodRef` 2); the reason defaults to "Corrige texto".
    #[must_use]
    pub fn amend<'a>(
        self,
        target: impl Into<CorrectionTarget>,
        reason: impl Into<Option<&'a str>>,
    ) -> Self {
        self.correct(target.into(), reason.into().unwrap_or("Corrige texto"), 2)
    }

    /// Makes the correction the only reference, keeping a leading test set one.
    fn correct(mut self, target: CorrectionTarget, reason: &str, code: i64) -> Self {
        let Some(document_type) = target.document_type else {
            return self.reject("The corrected document has an unknown type.");
        };
        let mut reference = ReferenceData::new(document_type, target.folio).reason(reason);
        reference.date = Some(target.date.unwrap_or_else(|| self.issue_date()));
        reference.reference_code = Some(code);

        let test_set = self.references.first().filter(|first| is_test_set(first));
        self.references = test_set.cloned().into_iter().chain([reference]).collect();
        self
    }
}

impl DocumentBuilder<CreditNote> {
    /// Same as [`modify`](Self::modify).
    #[must_use]
    pub fn discount<'a>(
        self,
        target: impl Into<CorrectionTarget>,
        reason: impl Into<Option<&'a str>>,
    ) -> Self {
        self.modify(target, reason)
    }
}

impl DocumentBuilder<DebitNote> {
    /// Same as [`modify`](Self::modify).
    #[must_use]
    pub fn charge<'a>(
        self,
        target: impl Into<CorrectionTarget>,
        reason: impl Into<Option<&'a str>>,
    ) -> Self {
        self.modify(target, reason)
    }
}

impl DocumentBuilder<DispatchGuide> {
    /// Sets the plates of the vehicle and its trailer.
    #[must_use]
    pub fn with_vehicle<'a>(
        mut self,
        plate: impl Into<String>,
        trailer_plate: impl Into<Option<&'a str>>,
    ) -> Self {
        self.transport.vehicle_plate = Some(plate.into());

        if let Some(trailer) = trailer_plate.into() {
            self.transport.trailer_plate = Some(trailer.to_owned());
        }

        self
    }

    /// Sets why the goods move (`IndTraslado`, 1 to 9).
    #[must_use]
    pub fn transfer_motive(mut self, motive: i64) -> Self {
        self.ind_traslado = Some(motive);
        self
    }

    /// Sets who pays the dispatch (`TipoDespacho`, 1 to 3).
    #[must_use]
    pub fn dispatch_type(mut self, dispatch: i64) -> Self {
        self.tipo_despacho = Some(dispatch);
        self
    }

    /// Sets the carrier.
    #[must_use]
    pub fn with_carrier(mut self, carrier: Rut) -> Self {
        self.transport.carrier_rut = Some(carrier);
        self
    }

    /// Sets the driver.
    #[must_use]
    pub fn with_driver(mut self, driver: Rut, name: impl Into<String>) -> Self {
        self.transport.driver_rut = Some(driver);
        self.transport.driver_name = Some(name.into());
        self
    }

    /// Sets where the goods go.
    #[must_use]
    pub fn to_destination<'a>(
        mut self,
        address: impl Into<String>,
        commune: impl Into<String>,
        city: impl Into<Option<&'a str>>,
    ) -> Self {
        self.transport.destination_address = Some(address.into());
        self.transport.destination_commune = Some(commune.into());

        if let Some(city) = city.into() {
            self.transport.destination_city = Some(city.to_owned());
        }

        self
    }

    /// Sets when the goods leave and arrive.
    #[must_use]
    pub fn with_transport_schedule(
        mut self,
        departure: DateTime,
        arrival: impl Into<Option<DateTime>>,
    ) -> Self {
        self.transport.departure_at = Some(departure);

        if let Some(arrival) = arrival.into() {
            self.transport.arrival_at = Some(arrival);
        }

        self
    }
}

/// Whether the reference is the SII certification set.
pub(super) fn is_test_set(reference: &ReferenceData) -> bool {
    reference.document_type == ReferenceDocumentType::Other(crate::enums::ReferenceType::TestSet)
}
