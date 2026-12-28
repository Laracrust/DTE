use laravel::db::Transaction;

/// Creates the `sii_inbound_document_payloads` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_inbound_document_payloads", |table| {
            table.id();
            table.foreign_id("sii_inbound_document_id").unique().references("sii_inbound_documents").cascade_on_delete();
            table.long_text("xml").nullable();
            table.timestamps();
        })
        .await
}
