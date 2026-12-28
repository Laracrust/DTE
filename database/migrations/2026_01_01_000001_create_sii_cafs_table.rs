use laracrust_rut::database::rut_columns;
use laravel::db::Transaction;

/// Creates the `sii_cafs` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_cafs", |table| {
            table.id();
            rut_columns(table, "issuer");
            table.tiny_integer("document_type").unsigned();
            table.integer("folio_from").unsigned();
            table.integer("folio_to").unsigned();
            table.integer("folio_current").unsigned();
            table.json("folio_annuled").nullable();
            table.date("authorized_on");
            table.date("expires_on").nullable();
            table.timestamp("depleted_at").nullable();
            table.long_text("xml");
            table.timestamps();
            table.unique(["issuer_num", "issuer_vd", "document_type", "folio_from", "folio_to"]);
        })
        .await
}
