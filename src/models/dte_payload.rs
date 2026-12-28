//! The blocks and XML of a document.

use laravel::db::{Condition, Json};
use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use serde::Serialize;

use super::SiiDte;
use crate::casts::{
    Block, Commission, GeoRef, HeaderIdDoc, HeaderTotals, Items, OtherCurrency, PayloadBlocks,
    Subtotal, TimberHandling,
};
use crate::data::{
    GlobalModifierData, IssuerData, Item, ReceiverData, ReferenceData, TransportData,
};

/// One row per document with its typed blocks, the signed XML and SII's answer.
#[model]
pub struct SiiDtePayload {
    /// Row key.
    pub id: i64,
    /// Document it belongs to.
    pub sii_dte_id: i64,
    /// `IdDoc`.
    pub header_id_doc: Option<Json<Block<HeaderIdDoc>>>,
    /// `Emisor`.
    pub header_issuer: Option<Json<Block<IssuerData>>>,
    /// `Receptor`.
    pub header_receiver: Option<Json<Block<ReceiverData>>>,
    /// `Transporte`.
    pub header_transport: Option<Json<Block<TransportData>>>,
    /// `Totales`.
    pub header_totals: Option<Json<HeaderTotals>>,
    /// `OtraMoneda`.
    pub header_other_currency: Option<Json<Block<OtherCurrency>>>,
    /// `Detalle`.
    pub detail_items: Option<Json<Items<Item>>>,
    /// `SubTotInfo`.
    pub subtotals: Option<Json<Items<Subtotal>>>,
    /// `DscRcgGlobal`.
    pub global_modifiers: Option<Json<Items<GlobalModifierData>>>,
    /// `Referencia`.
    pub references: Option<Json<Items<ReferenceData>>>,
    /// `Comisiones`.
    pub commissions: Option<Json<Items<Commission>>>,
    /// `GeoRefEmision`.
    pub emission_georef: Option<Json<Block<GeoRef>>>,
    /// `ManejoMadera`.
    pub timber_handling: Option<Json<Block<TimberHandling>>>,
    /// Signed XML as UTF-8 text.
    pub xml: Option<String>,
    /// SII's answer when it reported repairs or rejected.
    pub sii_response: Option<String>,
    /// When the row was created.
    pub created_at: Option<Timestamp>,
    /// When the row was last updated.
    pub updated_at: Option<Timestamp>,

    /// The document.
    #[belongs_to(foreign_key = "sii_dte_id")]
    pub dte: BelongsTo<SiiDte>,
}

/// Builds [`SiiDtePayload`] rows for tests and seeders.
#[factory(SiiDtePayload)]
pub struct SiiDtePayloadFactory;

impl SiiDtePayloadFactory {
    /// An empty item list and a placeholder XML under a new document.
    fn definition(_fake: &mut Faker) -> impl IntoCreate<SiiDtePayload> {
        create!(SiiDtePayload {
            dte: SiiDte::factory(),
            detail_items: Some(Json(Items::default())),
            xml: Some("<DTE/>".to_owned()),
        })
    }
}

impl SiiDtePayload {
    /// The blocks, with absent ones as PHP reads them.
    #[must_use]
    pub fn blocks(&self) -> PayloadBlocks {
        PayloadBlocks {
            header_id_doc: block(&self.header_id_doc),
            header_issuer: block(&self.header_issuer),
            header_receiver: block(&self.header_receiver),
            header_transport: block(&self.header_transport),
            header_totals: self.header_totals.as_ref().map(|totals| totals.0.clone()),
            header_other_currency: block(&self.header_other_currency),
            detail_items: items(&self.detail_items),
            subtotals: items(&self.subtotals),
            global_modifiers: items(&self.global_modifiers),
            references: items(&self.references),
            commissions: items(&self.commissions),
            emission_georef: block(&self.emission_georef),
            timber_handling: block(&self.timber_handling),
        }
    }

    /// Puts `blocks` in the columns without saving.
    pub fn set_blocks(&mut self, blocks: PayloadBlocks) {
        self.header_id_doc = blocks.header_id_doc.map(|block| Json(Block(Some(block))));
        self.header_issuer = blocks.header_issuer.map(|block| Json(Block(Some(block))));
        self.header_receiver = blocks.header_receiver.map(|block| Json(Block(Some(block))));
        self.header_transport = blocks
            .header_transport
            .map(|block| Json(Block(Some(block))));
        self.header_totals = blocks.header_totals.map(Json);
        self.header_other_currency = blocks
            .header_other_currency
            .map(|block| Json(Block(Some(block))));
        self.detail_items = Some(Json(blocks.detail_items));
        self.subtotals = Some(Json(blocks.subtotals));
        self.global_modifiers = Some(Json(blocks.global_modifiers));
        self.references = Some(Json(blocks.references));
        self.commissions = Some(Json(blocks.commissions));
        self.emission_georef = blocks.emission_georef.map(|block| Json(Block(Some(block))));
        self.timber_handling = blocks.timber_handling.map(|block| Json(Block(Some(block))));
    }

    /// Writes the block columns over the stored row.
    pub(crate) async fn save_blocks(&self) -> laravel::Result<()> {
        // `update!` skips what looks unchanged, so it starts from the stored row.
        let mut stored = Self::query()
            .use_write_connection()
            .find_or_fail(self.id)
            .await?;

        update!(stored {
            header_id_doc: self.header_id_doc.clone(),
            header_issuer: self.header_issuer.clone(),
            header_receiver: self.header_receiver.clone(),
            header_transport: self.header_transport.clone(),
            header_totals: self.header_totals.clone(),
            header_other_currency: self.header_other_currency.clone(),
            detail_items: self.detail_items.clone(),
            subtotals: self.subtotals.clone(),
            global_modifiers: self.global_modifiers.clone(),
            references: self.references.clone(),
            commissions: self.commissions.clone(),
            emission_georef: self.emission_georef.clone(),
            timber_handling: self.timber_handling.clone(),
        })
        .await?;

        Ok(())
    }

    /// Matches payloads with an answer from SII.
    pub fn has_repairs() -> Condition {
        Self::sii_response.is_not_null()
    }

    /// Matches payloads without one.
    pub fn lacks_repairs() -> Condition {
        Self::sii_response.is_null()
    }
}

/// The rows of a list column; none when it is absent.
fn items<T: Clone>(block: &Option<Json<Items<T>>>) -> Items<T> {
    block
        .as_ref()
        .map(|block| block.0.clone())
        .unwrap_or_default()
}

/// The value of a column that holds one block; `None` when it is absent or empty.
fn block<T: Serialize + Clone>(column: &Option<Json<Block<T>>>) -> Option<T> {
    column.as_ref().and_then(|block| block.0.0.clone())
}
