use laravel::db::Transaction;

/// Creates the `sii_dte_envelope_payloads` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_dte_envelope_payloads", |table| {
            table.id();
            table.foreign_id("sii_dte_envelope_id").unique().references("sii_dte_envelopes").cascade_on_delete();
            table.long_text("xml");
            table.long_text("sii_response").nullable();
            table.timestamps();
        })
        .await
}
