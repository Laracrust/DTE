use laravel::validation::InvalidInput;
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::data::{
    GlobalModifierData, IssuerData, Item, ReceiverData, ReferenceData, Taxes, TransportData,
    serialize_number,
};
use crate::enums::DteType;
use crate::validation::rules::check_document;

/// A block holding a list, stored as `{"items": [..]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Items<T> {
    /// The rows, in document order.
    pub items: Vec<T>,
}

impl<T> Default for Items<T> {
    /// Starts without rows.
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

/// Identification of the document (`IdDoc`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeaderIdDoc {
    /// Kind of document.
    pub document_type: DteType,
    /// Issue date as `YYYY-MM-DD`.
    pub issued_on: String,
    /// Whether line amounts are net (`IndMntNeto`).
    #[serde(default)]
    pub ind_mnt_neto: Option<i64>,
    /// Reason the goods move (`IndTraslado`).
    #[serde(default)]
    pub ind_traslado: Option<i64>,
    /// Who pays the dispatch (`TipoDespacho`).
    #[serde(default)]
    pub tipo_despacho: Option<i64>,
    /// Whether the invoice is exempt.
    #[serde(default)]
    pub tax_exempt: Option<bool>,
    /// Exempt amount that replaces the sum of the items.
    #[serde(default)]
    pub exempt_amount_override: Option<i64>,
    /// Payment condition and due date.
    #[serde(default)]
    pub payment: Option<PaymentBlock>,
    /// Set to 1 when the note gives no tax credit (`IndNoRebaja`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub non_rebillable: Option<i64>,
    /// Scheduled payments (`MntPagos`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payments: Option<Vec<DtePayment>>,
}

/// How and when the document is paid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentBlock {
    /// 1 cash, 2 credit, 3 free of charge.
    #[serde(deserialize_with = "text")]
    pub condition: String,
    /// Due date as `YYYY-MM-DD`.
    #[serde(default)]
    pub expiration_date: Option<String>,
}

/// One scheduled payment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DtePayment {
    /// Date as `YYYY-MM-DD`.
    pub date: String,
    /// Whole pesos.
    pub amount: i64,
    /// Note about the payment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gloss: Option<String>,
}

/// Amounts of the document (`Totales`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeaderTotals {
    /// Additional taxes and retentions by SII code.
    pub taxes: Taxes,
    /// Taxable amount.
    pub net: i64,
    /// Exempt amount.
    pub exempt: i64,
    /// IVA.
    pub tax: i64,
    /// Total to pay.
    pub total: i64,
    /// Amount that is not invoiced (`MontoNF`).
    pub non_billable: i64,
}

/// The same amounts in a foreign currency (`OtraMoneda`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OtherCurrency {
    /// Currency name as SII lists it.
    pub currency: String,
    /// Pesos per unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange_rate: Option<f64>,
    /// Taxable amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<f64>,
    /// Exempt amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exempt: Option<f64>,
    /// Meat slaughter base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub livestock_base: Option<f64>,
    /// Commercialization margin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commercial_margin: Option<f64>,
    /// IVA.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax: Option<f64>,
    /// Withheld taxes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld_taxes: Option<Vec<WithheldTax>>,
    /// IVA that is not withheld.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unretained_tax: Option<f64>,
    /// Total.
    #[serde(serialize_with = "serialize_number")]
    pub total: f64,
}

/// A tax withheld, in the foreign currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WithheldTax {
    /// SII tax code.
    #[serde(rename = "type")]
    pub kind: u32,
    /// Percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// Amount.
    #[serde(serialize_with = "serialize_number")]
    pub amount: f64,
}

/// An informative subtotal (`SubTotInfo`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Subtotal {
    /// Title of the subtotal.
    pub description: String,
    /// Position when printed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    /// Net amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net: Option<f64>,
    /// IVA.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax: Option<f64>,
    /// Additional taxes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_tax: Option<f64>,
    /// Exempt amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exempt: Option<f64>,
    /// Value of the subtotal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
    /// Detail line numbers it covers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_lines: Option<Vec<u32>>,
}

/// A commission or other charge (`Comisiones`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commission {
    /// `C` commission, `O` other charge.
    #[serde(rename = "type")]
    pub kind: String,
    /// What it is for.
    pub description: String,
    /// Percentage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// Net value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net: Option<i64>,
    /// Exempt value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exempt: Option<i64>,
    /// IVA.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax: Option<i64>,
}

/// Where the document was issued (`GeoRefEmision`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeoRef {
    /// Latitude.
    pub latitude: String,
    /// Longitude.
    pub longitude: String,
    /// SII code of the reference system.
    pub reference_system: u32,
}

/// Origin and destination of timber (`ManejoMadera`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimberHandling {
    /// Commune of the origin role.
    pub origin_commune: u32,
    /// Block of the origin role.
    pub origin_block: u32,
    /// Property of the origin role.
    pub origin_property: u32,
    /// Commune of the destination role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_commune: Option<u32>,
    /// Block of the destination role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_block: Option<u32>,
    /// Property of the destination role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_property: Option<u32>,
    /// CONAF management plan.
    pub conaf_plan_code: String,
    /// Notice of logging.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logging_notice: Option<String>,
    /// Origin latitude.
    pub origin_latitude: String,
    /// Origin longitude.
    pub origin_longitude: String,
    /// Destination latitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_latitude: Option<String>,
    /// Destination longitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_longitude: Option<String>,
    /// SII code of the reference system.
    pub reference_system: u32,
}

/// A block column as stored. PHP writes an empty block as `[]` or `{}`, read as absent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block<T: Serialize>(#[serde(serialize_with = "or_empty")] pub Option<T>);

impl<'de, T: Serialize + DeserializeOwned> Deserialize<'de> for Block<T> {
    /// Reads the block, or nothing from an empty array, object or `null`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let is_empty = value.is_null()
            || value.as_array().is_some_and(Vec::is_empty)
            || value.as_object().is_some_and(serde_json::Map::is_empty);

        if is_empty {
            return Ok(Self(None));
        }

        T::deserialize(value)
            .map(|block| Self(Some(block)))
            .map_err(D::Error::custom)
    }
}

/// Every block of a document. An absent block serializes as `[]`, as PHP writes an empty one.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PayloadBlocks {
    /// `IdDoc`.
    #[serde(serialize_with = "or_empty")]
    pub header_id_doc: Option<HeaderIdDoc>,
    /// `Emisor`.
    #[serde(serialize_with = "or_empty")]
    pub header_issuer: Option<IssuerData>,
    /// `Receptor`.
    #[serde(serialize_with = "or_empty")]
    pub header_receiver: Option<ReceiverData>,
    /// `Transporte`.
    #[serde(serialize_with = "or_empty")]
    pub header_transport: Option<TransportData>,
    /// `Totales`.
    #[serde(serialize_with = "or_empty")]
    pub header_totals: Option<HeaderTotals>,
    /// `OtraMoneda`.
    #[serde(serialize_with = "or_empty")]
    pub header_other_currency: Option<OtherCurrency>,
    /// `Detalle`.
    pub detail_items: Items<Item>,
    /// `SubTotInfo`.
    pub subtotals: Items<Subtotal>,
    /// `DscRcgGlobal`.
    pub global_modifiers: Items<GlobalModifierData>,
    /// `Referencia`.
    pub references: Items<ReferenceData>,
    /// `Comisiones`.
    pub commissions: Items<Commission>,
    /// `GeoRefEmision`.
    #[serde(serialize_with = "or_empty")]
    pub emission_georef: Option<GeoRef>,
    /// `ManejoMadera`.
    #[serde(serialize_with = "or_empty")]
    pub timber_handling: Option<TimberHandling>,
}

impl PayloadBlocks {
    /// Checks the blocks against the XSD constraint tables.
    ///
    /// # Errors
    ///
    /// Returns an [`InvalidInput`] keyed by `column.path`.
    pub fn validate(&self) -> Result<(), InvalidInput> {
        let mut blocks = serde_json::to_value(self)
            .map_err(|error| InvalidInput::new().with("data", error.to_string()))?;

        if let Value::Object(columns) = &mut blocks {
            columns.retain(|_, block| !block.as_array().is_some_and(Vec::is_empty));
        }

        check_document(&blocks)
    }
}

/// Writes `[]` for an absent block.
fn or_empty<T: Serialize, S: Serializer>(
    block: &Option<T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match block {
        Some(block) => block.serialize(serializer),
        None => <[u8; 0]>::default().serialize(serializer),
    }
}

/// Reads a text that may have been stored as a number.
fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(text) => Ok(text),
        Value::Number(number) => Ok(number.to_string()),
        value => Err(D::Error::custom(format!("expected text, got {value}"))),
    }
}
