use laravel::db::Transaction;

/// Creates the `sii_interchange_logs` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_interchange_logs", |table| {
            table.id();
            table.foreign_id("sii_dte_envelope_id").nullable().references("sii_dte_envelopes").null_on_delete();
            table.string("message_id").nullable().unique();
            table.string("direction").length(20);
            table.string("type").length(40);
            table.string("sender");
            table.string("recipient");
            table.string("subject").nullable();
            table.long_text("raw_email").nullable();
            table.long_text("response_xml").nullable();
            table.json("data").nullable();
            table.timestamp("processed_at").nullable();
            table.timestamps();
            table.index(["direction"]);
            table.index(["type"]);
        })
        .await
}
