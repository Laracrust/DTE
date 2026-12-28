use laracrust_rut::database::rut_columns;
use laravel::db::Transaction;

/// Creates the `sii_inbound_documents` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_inbound_documents", |table| {
            table.id();
            table.foreign_id("sii_interchange_log_id").nullable().references("sii_interchange_logs").null_on_delete();
            rut_columns(table, "issuer");
            rut_columns(table, "receiver");
            table.tiny_integer("document_type").unsigned();
            table.integer("folio").unsigned();
            table.date("issued_on");
            table.integer("amount_total").unsigned();
            table.string("status").default("received");
            table.string("claim_status").nullable();
            table.timestamp("received_at").nullable();
            table.timestamp("validated_at").nullable();
            table.timestamp("claimed_at").nullable();
            table.timestamps();
            // The conventional name passes the 63 characters of PostgreSQL and MySQL's 64.
            table
                .unique(["issuer_num", "issuer_vd", "receiver_num", "receiver_vd", "document_type", "folio"])
                .name("sii_inbound_documents_identity_unique");
            table.index(["status"]);
            table.index(["claim_status"]);
        })
        .await
}
