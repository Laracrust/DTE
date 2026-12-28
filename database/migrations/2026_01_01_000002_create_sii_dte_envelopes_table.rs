use laracrust_rut::database::rut_columns;
use laravel::db::Transaction;

/// Creates the `sii_dte_envelopes` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_dte_envelopes", |table| {
            table.id();
            rut_columns(table, "issuer");
            rut_columns(table, "sender");
            table.string("type").length(20);
            table.string("track_id").nullable().unique();
            table.date("resolution_date");
            table.integer("resolution_number").unsigned();
            table.string("status").default("pending");
            table.timestamp("uploaded_at").nullable();
            table.timestamp("accepted_at").nullable();
            table.json("repairs").nullable();
            table.timestamp("rejected_at").nullable();
            table.timestamp("poll_at").nullable();
            table.timestamps();
            table.index(["issuer_num", "issuer_vd"]);
            table.index(["sender_num", "sender_vd"]);
            table.index(["status"]);
        })
        .await
}
