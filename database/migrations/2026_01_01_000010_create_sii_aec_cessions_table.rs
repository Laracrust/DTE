use laracrust_rut::database::rut_columns;
use laravel::db::Transaction;

/// Creates the `sii_aec_cessions` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_aec_cessions", |table| {
            table.id();
            table.foreign_id("sii_dte_id").references("sii_dtes").cascade_on_delete();
            table.integer("cession_number").unsigned().default(1);
            rut_columns(table, "assignee");
            table.integer("amount_total").unsigned();
            table.date("last_due_on");
            table.text("terms").nullable();
            table.json("data").nullable();
            table.long_text("xml").nullable();
            table.string("track_id").nullable().unique();
            table.string("status").default("pending");
            table.timestamp("submitted_at").nullable();
            table.timestamp("accepted_at").nullable();
            table.timestamp("rejected_at").nullable();
            table.timestamps();
            table.unique(["sii_dte_id", "cession_number"]);
            table.index(["status"]);
        })
        .await
}
