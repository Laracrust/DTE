//! The behaviour every builder shares.

use std::marker::PhantomData;

use laracrust_rut::Rut;
use laravel::time::civil::Date;
use serde_json::{Map, Value};

use super::DocumentKind;
use super::kinds::is_test_set;
use crate::caf::today;
use crate::casts::{HeaderIdDoc, HeaderTotals, Items, PayloadBlocks, PaymentBlock};
use crate::contracts::{Issuable, IssuerResolver, Itemable, NewDocument, Receivable};
use crate::data::{
    ActivityCode, GlobalModifierData, IssuerData, Item, PaymentTermData, ReceiverData,
    ReferenceData, ReferenceDocumentType, TransportData,
};
use crate::enums::{DteType, ModifierTarget, ReferenceType, SiiRut};
use crate::error::DteError;
use crate::models::{SiiDte, SiiDtePayload, SiiDteReference, TotalsCalculator};

/// Most lines of a document.
const MAX_ITEMS: usize = 60;
/// Most references of a document.
const MAX_REFERENCES: usize = 40;

/// Collects the input of a document of kind `K`, validates it, stores it and compiles it.
///
/// ```no_run
/// use laracrust_dte::builders::ReceiptBuilder;
/// use laracrust_dte::Item;
///
/// # async fn example() -> laravel::Result<()> {
/// let receipt = ReceiptBuilder::new().add_item(Item::new("Bread", 1_190)).build_sync().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct DocumentBuilder<K> {
    issuer: Option<IssuerData>,
    receiver: Option<ReceiverData>,
    dte: Option<SiiDte>,
    items: Vec<Item>,
    pub(super) references: Vec<ReferenceData>,
    modifiers: Vec<GlobalModifierData>,
    issued_on: Option<Date>,
    non_billable: i64,
    metadata: Option<Map<String, Value>>,
    ind_mnt_neto: Option<i64>,
    common_use_iva: bool,
    pub(super) tax_exempt: bool,
    pub(super) exempt_override: Option<i64>,
    pub(super) payment: Option<PaymentTermData>,
    pub(super) transport: TransportData,
    pub(super) ind_traslado: Option<i64>,
    pub(super) tipo_despacho: Option<i64>,
    invalid: Option<String>,
    kind: PhantomData<K>,
}

impl<K: DocumentKind> Default for DocumentBuilder<K> {
    /// An empty document.
    fn default() -> Self {
        Self::new()
    }
}

impl<K: DocumentKind> DocumentBuilder<K> {
    /// Starts an empty document, issued today in Santiago unless [`issued_on`](Self::issued_on)
    /// says otherwise.
    #[must_use]
    pub fn new() -> Self {
        Self {
            issuer: None,
            receiver: None,
            dte: None,
            items: Vec::new(),
            references: Vec::new(),
            modifiers: Vec::new(),
            issued_on: None,
            non_billable: 0,
            metadata: None,
            ind_mnt_neto: None,
            common_use_iva: false,
            tax_exempt: false,
            exempt_override: None,
            payment: None,
            transport: TransportData::new(),
            ind_traslado: None,
            tipo_despacho: None,
            invalid: None,
            kind: PhantomData,
        }
    }

    /// Rebuilds the builder of a stored document, to change it or try it again with the same row.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::NoRetry`] when `K` is not the kind of the document and
    /// [`DteError::MissingPayload`] without a payload.
    pub async fn hydrate(dte: &SiiDte) -> laravel::Result<Self> {
        let document_type = dte.dte_type()?;
        let exempt_invoice = K::TYPE == DteType::Invoice && document_type == DteType::InvoiceExempt;

        if document_type != K::TYPE && !exempt_invoice {
            return Err(DteError::NoRetry(dte.document_type).into());
        }

        let blocks = SiiDtePayload::query()
            .use_write_connection()
            .filter(SiiDtePayload::sii_dte_id.eq(dte.id))
            .first()
            .await?
            .ok_or(DteError::MissingPayload)?
            .blocks();
        let id_doc = blocks.header_id_doc;
        let mut builder = Self::new();

        builder.dte = Some(dte.clone());
        builder.issuer = blocks.header_issuer;
        builder.receiver = blocks.header_receiver;
        builder.items = blocks.detail_items.items;
        builder.references = blocks.references.items;
        builder.modifiers = blocks.global_modifiers.items;
        builder.non_billable = blocks.header_totals.map_or(0, |totals| totals.non_billable);
        builder.common_use_iva = dte.iva_common_use;
        // PHP forgets the metadata and `IndMntNeto` here, so a rebuild erases them.
        builder.metadata = dte.metadata.as_ref().map(|json| json.0.clone());

        if let Some(transport) = blocks.header_transport {
            builder.transport = transport;
        }

        if let Some(id_doc) = id_doc {
            builder.issued_on = id_doc.issued_on.parse().ok();
            builder.ind_mnt_neto = id_doc.ind_mnt_neto;
            builder.ind_traslado = id_doc.ind_traslado;
            builder.tipo_despacho = id_doc.tipo_despacho;
            builder.tax_exempt = id_doc.tax_exempt.unwrap_or(false);
            builder.exempt_override = id_doc.exempt_amount_override;
            builder.payment = id_doc.payment.and_then(|payment| {
                let date = payment.expiration_date?.parse().ok()?;

                Some(PaymentTermData::new(payment.condition, date))
            });
        }

        Ok(builder)
    }

    /// Sets who issues it; without it the bound [`IssuerResolver`] answers.
    #[must_use]
    pub fn issued_by(mut self, issuer: impl Issuable) -> Self {
        self.issuer = Some(issuer.to_issuer());
        self
    }

    /// Sets who receives it.
    #[must_use]
    pub fn received_by(mut self, receiver: impl Receivable) -> Self {
        self.receiver = Some(receiver.to_receiver());
        self
    }

    /// Sets the accounting date.
    #[must_use]
    pub fn issued_on(mut self, date: Date) -> Self {
        self.issued_on = Some(date);
        self
    }

    /// Attaches application data to the stored document.
    #[must_use]
    pub fn with_metadata(mut self, metadata: impl IntoIterator<Item = (String, Value)>) -> Self {
        self.metadata = Some(metadata.into_iter().collect());
        self
    }

    /// Sets `IndMntNeto` of receipts: 0 gross prices, 1 net prices, 2 gross with explicit net.
    #[must_use]
    pub fn with_net_amount_indicator(mut self, indicator: i64) -> Self {
        self.ind_mnt_neto = Some(indicator);
        self
    }

    /// Sets the amount that is not invoiced (`MontoNF`); a negative one counts as zero.
    #[must_use]
    pub fn non_billable_amount(mut self, amount: i64) -> Self {
        self.non_billable = amount.max(0);
        self
    }

    /// Flags a purchase whose IVA is of common use, for the purchase book.
    #[must_use]
    pub fn with_common_use_iva(mut self, common_use: bool) -> Self {
        self.common_use_iva = common_use;
        self
    }

    /// Adds a line. A line of zero units is a tax-only one and loses its price.
    #[must_use]
    pub fn add_item(mut self, item: impl Itemable) -> Self {
        let mut item = item.to_item();

        if item.unit_price < 0.0 {
            return self.reject("The item unit price must not be negative.");
        }

        if item.quantity <= 0.0 {
            item.unit_price = 0.0;
        }

        self.items.push(item);
        self
    }

    /// Adds a reference to another document.
    #[must_use]
    pub fn add_reference(mut self, reference: ReferenceData) -> Self {
        self.references.push(reference);
        self
    }

    /// Makes the SII certification case, such as `5034081-1`, the first reference. Set the issue
    /// date before it, because the reference takes it.
    #[must_use]
    pub fn for_test_case(mut self, case: &str) -> Self {
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());

        if !case
            .split_once('-')
            .is_some_and(|(set, number)| digits(set) && digits(number))
        {
            return self.reject(&format!(
                "Invalid test case format [{case}]. Expected \"NNNNN-N\" (e.g. \"5034081-1\")."
            ));
        }

        let reference = ReferenceData::new(ReferenceType::TestSet, "0")
            .date(self.issue_date())
            .reason(format!("CASO {case}"));

        if self.references.first().is_some_and(is_test_set) {
            self.references[0] = reference;
        } else {
            self.references.insert(0, reference);
        }

        self
    }

    /// Removes every reference.
    #[must_use]
    pub fn clear_references(mut self) -> Self {
        self.references.clear();
        self
    }

    /// Takes `value` pesos, or percent of the amounts `target` names, off the document.
    #[must_use]
    pub fn global_discount<'a>(
        self,
        value: impl Into<f64>,
        is_percent: bool,
        target: ModifierTarget,
        description: impl Into<Option<&'a str>>,
    ) -> Self {
        self.global_modifier("D", value.into(), is_percent, target, description.into())
    }

    /// Adds `value` pesos, or percent of the amounts `target` names, to the document.
    #[must_use]
    pub fn global_surcharge<'a>(
        self,
        value: impl Into<f64>,
        is_percent: bool,
        target: ModifierTarget,
        description: impl Into<Option<&'a str>>,
    ) -> Self {
        self.global_modifier("R", value.into(), is_percent, target, description.into())
    }

    /// The lines added so far.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The references added so far.
    #[must_use]
    pub fn references(&self) -> &[ReferenceData] {
        &self.references
    }

    /// The global discounts and surcharges added so far.
    #[must_use]
    pub fn global_modifiers(&self) -> &[GlobalModifierData] {
        &self.modifiers
    }

    /// The transport details.
    #[must_use]
    pub fn transport(&self) -> &TransportData {
        &self.transport
    }

    /// The receiver, when one was set.
    #[must_use]
    pub fn receiver(&self) -> Option<&ReceiverData> {
        self.receiver.as_ref()
    }

    /// The stored document a hydrated builder rewrites.
    #[must_use]
    pub fn dte(&self) -> Option<&SiiDte> {
        self.dte.as_ref()
    }

    /// The `IndMntNeto` set, if any.
    #[must_use]
    pub fn net_amount_indicator(&self) -> Option<i64> {
        self.ind_mnt_neto
    }

    /// The amount that is not invoiced.
    #[must_use]
    pub fn get_non_billable_amount(&self) -> i64 {
        self.non_billable
    }

    /// Whether the IVA is of common use.
    #[must_use]
    pub fn has_common_use_iva(&self) -> bool {
        self.common_use_iva
    }

    /// The kind of document that will be built.
    #[must_use]
    pub fn document_type(&self) -> DteType {
        if self.tax_exempt {
            DteType::InvoiceExempt
        } else {
            K::TYPE
        }
    }

    /// The issuer: the one set, or else the one of the bound [`IssuerResolver`].
    ///
    /// # Errors
    ///
    /// Returns [`DteError::MissingIssuer`] when there is neither.
    pub async fn issuer(&self) -> laravel::Result<IssuerData> {
        match &self.issuer {
            Some(issuer) => Ok(issuer.clone()),
            None => default_issuer()
                .await?
                .ok_or(DteError::MissingIssuer.into()),
        }
    }

    /// The whole pesos of one line, after its discount.
    #[must_use]
    pub fn item_amount(&self, item: &Item) -> i64 {
        item.calculate_amount()
    }

    /// The amounts of the document.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidIvaRate`] for a wrong configured rate.
    pub fn totals(&self) -> laravel::Result<HeaderTotals> {
        let mut totals = TotalsCalculator::from_config()?.calculate(
            &self.items,
            &self.modifiers,
            self.document_type(),
            self.exempt_override,
            None,
        );
        totals.non_billable = self.non_billable;

        Ok(totals)
    }

    /// Checks the input, without writing anything.
    ///
    /// # Errors
    ///
    /// Returns the broken rule: a [`DteError`], or an
    /// [`InvalidInput`](laravel::validation::InvalidInput) for the SII field limits.
    pub async fn validate(&self) -> laravel::Result<()> {
        self.prepare(false).await.map(|_| ())
    }

    /// Stores the document as a draft that can still be changed.
    ///
    /// # Errors
    ///
    /// Those of [`validate`](Self::validate); [`DteError::NotDraft`] when a hydrated document is
    /// no longer a draft; fails when the rows can't be written.
    pub async fn draft(self) -> laravel::Result<SiiDte> {
        let document = Box::pin(self.prepare(true)).await?;

        Box::pin(crate::lifecycle::persist(document)).await
    }

    /// Stores the document and queues its compilation.
    ///
    /// # Errors
    ///
    /// Those of [`validate`](Self::validate) and of storing and queueing.
    pub async fn build(self) -> laravel::Result<SiiDte> {
        let document = Box::pin(self.prepare(false)).await?;
        let dte = Box::pin(crate::lifecycle::persist(document)).await?;

        Box::pin(crate::lifecycle::compile_queued(dte)).await
    }

    /// Stores the document and compiles its XML now.
    ///
    /// A document left without folio comes back as `requires_caf`.
    ///
    /// # Errors
    ///
    /// Those of [`validate`](Self::validate) and of the compilation, which returns the document
    /// to draft.
    pub async fn build_sync(self) -> laravel::Result<SiiDte> {
        let document = Box::pin(self.prepare(false)).await?;
        let dte = Box::pin(crate::lifecycle::persist(document)).await?;

        Box::pin(crate::lifecycle::compile_now(dte)).await
    }

    /// Builds the document and queues an envelope of its own.
    ///
    /// # Errors
    ///
    /// Those of [`build_sync`](Self::build_sync) and [`SiiDte::send`].
    pub async fn send(self) -> laravel::Result<crate::models::SiiDteEnvelope> {
        let dte = Box::pin(self.build_sync()).await?;

        dte.send().await
    }

    /// Like [`send`](Self::send), uploading the envelope now.
    ///
    /// # Errors
    ///
    /// Those of [`send`](Self::send).
    pub async fn send_sync(self) -> laravel::Result<crate::models::SiiDteEnvelope> {
        let dte = Box::pin(self.build_sync()).await?;

        dte.send_sync().await
    }

    /// The issue date, today in Santiago when none was set.
    pub(super) fn issue_date(&self) -> Date {
        // Santiago's zone data is always there; UTC's date is the last resort.
        self.issued_on
            .unwrap_or_else(|| today().unwrap_or_else(|_| laravel::now().date()))
    }

    /// Records the first input that cannot be accepted, for `validate` to report.
    pub(super) fn reject(mut self, message: &str) -> Self {
        self.invalid.get_or_insert_with(|| message.to_owned());
        self
    }

    /// Adds a discount (`D`) or surcharge (`R`).
    fn global_modifier(
        mut self,
        kind: &str,
        value: f64,
        is_percent: bool,
        target: ModifierTarget,
        description: Option<&str>,
    ) -> Self {
        if value < 0.0 || !value.is_finite() {
            return self.reject("Global modifier value must be positive.");
        }

        if is_percent && value > 100.0 {
            return self.reject("Global percentage modifier cannot be greater than 100.");
        }

        let mut modifier =
            GlobalModifierData::new(kind, if is_percent { "%" } else { "$" }, value).target(target);
        modifier.description = description.map(str::to_owned);
        self.modifiers.push(modifier);
        self
    }

    /// Checks the input and gathers what the store writes.
    async fn prepare(&self, draft: bool) -> laravel::Result<NewDocument> {
        self.check_input()?;

        let issuer = self.issuer().await?;
        let receiver = self.receiver_block();
        let receiver_rut: Rut = receiver
            .as_ref()
            .map(|receiver| receiver.rut.clone())
            .ok_or(DteError::MissingReceiver)?;

        if self.items.is_empty() {
            return Err(DteError::NoItems.into());
        }

        let totals = self.totals()?;
        let amounts = [
            totals.net,
            totals.exempt,
            totals.tax,
            totals.total,
            totals.non_billable,
        ];

        if amounts.iter().any(|amount| *amount < 0) {
            return Err(DteError::NegativeTotals.into());
        }

        self.check_kind(&issuer).await?;

        let blocks = self
            .blocks(issuer.clone(), receiver, totals.clone())
            .await?;
        // The XSD rules catch SII rejections before a folio is burned.
        blocks.validate()?;

        Ok(NewDocument {
            existing: self.dte.clone(),
            draft,
            issuer: issuer.rut,
            receiver: receiver_rut,
            document_type: self.document_type(),
            issued_on: self.issue_date(),
            metadata: self.metadata.clone(),
            totals,
            iva_common_use: self.common_use_iva,
            blocks,
        })
    }

    /// The checks PHP makes while the input is added.
    fn check_input(&self) -> laravel::Result<()> {
        let invalid = |message: &str| Err(DteError::InvalidInput(message.to_owned()).into());

        if let Some(message) = &self.invalid {
            return invalid(message);
        }

        if self.items.len() > MAX_ITEMS {
            return invalid("A DTE cannot contain more than 60 item lines.");
        }

        if self.references.len() > MAX_REFERENCES {
            return invalid("A DTE cannot contain more than 40 references.");
        }

        // The totals of an exempt document only apply modifiers of the exempt amounts.
        let taxable = i64::from(ModifierTarget::Default.code());

        if self.tax_exempt && self.modifiers.iter().any(|m| m.target == taxable) {
            return invalid(
                "An exempt document has no taxable amount: target its global discount or \
                 surcharge at the exempt items.",
            );
        }

        for item in &self.items {
            if !(0.0..=100.0).contains(&item.discount_percentage) {
                return invalid("The item discount percentage must be between 0 and 100.");
            }

            if item.quantity > 0.0 && item.unit_price <= 0.0 {
                return invalid("The item unit price must be greater than zero.");
            }

            item.validate()?;
        }

        if self.exempt_override.is_some_and(|amount| amount < 0) {
            return invalid("The exempt amount override cannot be negative.");
        }

        if self
            .ind_mnt_neto
            .is_some_and(|value| !(0..=2).contains(&value))
        {
            return invalid("IndMntNeto must be 0, 1, or 2.");
        }

        Ok(())
    }

    /// The rules of this kind of document.
    async fn check_kind(&self, issuer: &IssuerData) -> laravel::Result<()> {
        match K::TYPE {
            DteType::Invoice => {
                self.check_business_receiver()?;

                let sum = |exempt: bool| -> i64 {
                    self.items
                        .iter()
                        .filter(|item| item.exempt == exempt)
                        .map(Item::calculate_amount)
                        .sum()
                };

                if !self.tax_exempt && sum(false) == 0 && sum(true) > 0 {
                    return Err(DteError::ExemptItemsOnly.into());
                }
            }
            DteType::Receipt => {
                if self
                    .items
                    .iter()
                    .any(|item| item.exempt && item.calculate_amount() > 0)
                {
                    return Err(DteError::ExemptReceiptItems.into());
                }
            }
            DteType::CreditNote | DteType::DebitNote => {
                self.check_business_receiver()?;

                if self.references.is_empty() {
                    return Err(DteError::MissingReference(K::TYPE.label()).into());
                }

                if K::TYPE == DteType::CreditNote {
                    self.check_annulment(issuer).await?;
                }
            }
            DteType::DispatchGuide | DteType::PurchaseInvoice => self.check_business_receiver()?,
            _ => {}
        }

        Ok(())
    }

    /// Companies must state their activity, address and commune.
    fn check_business_receiver(&self) -> Result<(), DteError> {
        self.receiver
            .as_ref()
            .filter(|r| r.activity.is_some() && r.address.is_some() && r.commune.is_some())
            .map(|_| ())
            .ok_or(DteError::IncompleteReceiver)
    }

    /// Refuses a second annulment of the same invoice of ours.
    async fn check_annulment(&self, issuer: &IssuerData) -> laravel::Result<()> {
        let invoice = self.references.iter().find_map(|reference| {
            let ReferenceDocumentType::Dte(
                document_type @ (DteType::Invoice | DteType::InvoiceExempt),
            ) = reference.document_type
            else {
                return None;
            };
            let folio = reference.folio.as_deref()?;

            (reference.reference_code == Some(1)).then_some((document_type, folio))
        });
        let Some((document_type, folio)) = invoice else {
            return Ok(());
        };
        let Ok(number) = folio.parse::<u32>() else {
            return Ok(());
        };
        let found = SiiDte::query()
            .filter(
                SiiDte::issuer.eq(&issuer.rut)
                    & SiiDte::where_document_type(document_type)
                    & SiiDte::folio.eq(number),
            )
            .first()
            .await?;
        let Some(found) = found else { return Ok(()) };
        let conflict: Option<SiiDteReference> = found.conflicting_annulment_credit_note().await?;

        // A credit note being rebuilt is not in conflict with itself.
        if conflict.is_some_and(|row| Some(row.sii_dte_id) != self.dte.as_ref().map(|d| d.id)) {
            return Err(DteError::AlreadyAnnulled(folio.to_owned()).into());
        }

        Ok(())
    }

    /// The receiver as stored; a receipt without one goes to the anonymous consumer.
    fn receiver_block(&self) -> Option<ReceiverData> {
        match &self.receiver {
            Some(receiver) => Some(receiver.clone()),
            None if K::TYPE == DteType::Receipt => {
                Some(ReceiverData::new(SiiRut::Consumer.to_rut(), "Sin nombre"))
            }
            None => None,
        }
    }

    /// The payload blocks as PHP writes them. Blocks no builder fills stay empty.
    async fn blocks(
        &self,
        issuer: IssuerData,
        receiver: Option<ReceiverData>,
        totals: HeaderTotals,
    ) -> laravel::Result<PayloadBlocks> {
        let is_invoice = K::TYPE == DteType::Invoice;
        let is_guide = K::TYPE == DteType::DispatchGuide;

        Ok(PayloadBlocks {
            header_id_doc: Some(HeaderIdDoc {
                document_type: self.document_type(),
                issued_on: self.issue_date().to_string(),
                ind_mnt_neto: self.ind_mnt_neto,
                ind_traslado: self.ind_traslado.filter(|_| is_guide),
                tipo_despacho: self.tipo_despacho.filter(|_| is_guide),
                tax_exempt: is_invoice.then_some(self.tax_exempt),
                exempt_amount_override: self.exempt_override,
                payment: self.payment.as_ref().map(|term| PaymentBlock {
                    condition: term.condition.clone(),
                    expiration_date: Some(term.expiration_date.to_string()),
                }),
                non_rebillable: None,
                payments: None,
            }),
            header_issuer: Some(issuer_block(issuer).await?),
            header_receiver: receiver,
            header_transport: is_guide.then(|| self.transport.clone()),
            header_totals: Some(totals),
            detail_items: Items {
                items: self.items.clone(),
            },
            references: Items {
                items: self.references.clone(),
            },
            global_modifiers: Items {
                items: self.modifiers.clone(),
            },
            ..PayloadBlocks::default()
        })
    }
}

/// The issuer of the bound resolver for no particular RUT.
async fn default_issuer() -> laravel::Result<Option<IssuerData>> {
    laravel::resolve::<dyn IssuerResolver>()
        .await?
        .issuer(None)
        .await
}

/// Fills the optional contact and resolution data from the default issuer, and lists the
/// activity codes, as PHP stores them.
async fn issuer_block(mut issuer: IssuerData) -> laravel::Result<IssuerData> {
    if let Some(company) = default_issuer().await? {
        issuer.telephone = issuer.telephone.or(company.telephone);
        issuer.email = issuer.email.or(company.email);
        issuer.branch = issuer.branch.or(company.branch);

        if issuer.resolution_date.is_empty() {
            issuer.resolution_date = company.resolution_date;
            issuer.resolution_number = company.resolution_number;
        }
    }

    issuer.activity_code = match issuer.activity_code {
        ActivityCode::One(code) => ActivityCode::Many(vec![code]),
        codes => codes,
    };

    Ok(issuer)
}

impl Issuable for IssuerData {
    /// The data itself.
    fn to_issuer(&self) -> IssuerData {
        self.clone()
    }
}

impl Receivable for ReceiverData {
    /// The data itself.
    fn to_receiver(&self) -> ReceiverData {
        self.clone()
    }
}

impl Itemable for Item {
    /// The line itself.
    fn to_item(&self) -> Item {
        self.clone()
    }
}
