use laravel::db::Transaction;

/// Creates the `sii_dte_references` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_dte_references", |table| {
            table.id();
            table.foreign_id("sii_dte_id").references("sii_dtes").cascade_on_delete();
            table.foreign_id("target_dte_id").nullable().references("sii_dtes").null_on_delete();
            table.string("document_type").length(4);
            table.string("folio").nullable();
            table.date("date").nullable();
            table.string("reason").nullable();
            table.tiny_integer("reference_code").unsigned().nullable();
            table.timestamps();
            table.index(["target_dte_id"]);
        })
        .await
}
