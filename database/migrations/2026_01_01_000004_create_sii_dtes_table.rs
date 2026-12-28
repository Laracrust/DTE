use laracrust_rut::database::rut_columns;
use laravel::db::Transaction;

/// Creates the `sii_dtes` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_dtes", |table| {
            table.id();
            table.foreign_id("sii_caf_id").nullable().references("sii_cafs").null_on_delete();
            table.foreign_id("sii_dte_envelope_id").nullable().references("sii_dte_envelopes").null_on_delete();
            table.foreign_id("sii_iecv_id").nullable().references("sii_iecvs").null_on_delete();
            table.json("metadata").nullable();
            table.tiny_integer("pack_retries").unsigned().default(0);
            rut_columns(table, "issuer");
            rut_columns(table, "receiver");
            table.tiny_integer("document_type").unsigned();
            table.integer("folio").unsigned().nullable();
            table.date("issued_on").nullable();
            table.integer("amount_net").unsigned().default(0);
            table.integer("amount_exempt").unsigned().default(0);
            table.integer("amount_taxes").unsigned().default(0);
            table.json("taxes").nullable();
            table.boolean("iva_common_use").default(false);
            table.integer("amount_total").unsigned().default(0);
            table.string("status").default("draft");
            table.timestamp("acknowledged_at").nullable();
            table.timestamp("accepted_at").nullable();
            table.json("repairs").nullable();
            table.json("failure").nullable();
            table.timestamp("rejected_at").nullable();
            table.timestamps();
            table.unique(["issuer_num", "issuer_vd", "document_type", "folio"]);
            table.index(["sii_dte_envelope_id"]);
            table.index(["issuer_num", "issuer_vd"]);
            table.index(["receiver_num", "receiver_vd"]);
            table.index(["issued_on"]);
            table.index(["status"]);
        })
        .await
}
