use laravel::db::Transaction;

/// Creates the `sii_dte_payloads` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_dte_payloads", |table| {
            table.id();
            table.foreign_id("sii_dte_id").unique().references("sii_dtes").cascade_on_delete();
            table.json("header_id_doc").nullable();
            table.json("header_issuer").nullable();
            table.json("header_receiver").nullable();
            table.json("header_transport").nullable();
            table.json("header_totals").nullable();
            table.json("header_other_currency").nullable();
            table.json("detail_items").nullable();
            table.json("subtotals").nullable();
            table.json("global_modifiers").nullable();
            table.json("references").nullable();
            table.json("commissions").nullable();
            table.json("emission_georef").nullable();
            table.json("timber_handling").nullable();
            table.long_text("xml").nullable();
            table.long_text("sii_response").nullable();
            table.timestamps();
        })
        .await
}
