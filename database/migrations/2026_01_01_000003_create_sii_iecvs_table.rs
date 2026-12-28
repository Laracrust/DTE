use laracrust_rut::database::rut_columns;
use laravel::db::{Driver, Transaction};

/// Creates the `sii_iecvs` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sii_iecvs", |table| {
            table.id();
            rut_columns(table, "issuer");
            rut_columns(table, "sender");
            table.string("type").length(20);
            table.string("period").length(7);
            table.date("resolution_date");
            table.integer("resolution_number").unsigned();
            table.long_text("xml").nullable();
            table.string("track_id").nullable().unique();
            table.string("status").default("pending");
            table.json("errors").nullable();
            table.timestamp("uploaded_at").nullable();
            table.timestamp("accepted_at").nullable();
            table.timestamp("rejected_at").nullable();
            table.timestamp("poll_at").nullable();
            table.timestamps();
            table.index(["issuer_num", "issuer_vd"]);
            table.index(["sender_num", "sender_vd"]);
            table.index(["status"]);
        })
        .await?;

    // One in-flight book per issuer, operation and period. Books SII ruled on, or that failed,
    // are left out so a period can be filed again.
    let statements: &[&str] = match tx.driver() {
        Driver::Postgres | Driver::Sqlite => &[
            "CREATE UNIQUE INDEX sii_iecvs_period_unique ON sii_iecvs (issuer_num, issuer_vd, type, period) \
             WHERE status NOT IN ('accepted', 'rejected', 'failed')",
        ],
        // MySQL and MariaDB have no partial indexes: a NULL in a unique key never collides.
        Driver::MySql | Driver::MariaDb => &[
            "ALTER TABLE sii_iecvs ADD COLUMN in_flight TINYINT AS \
             (CASE WHEN status IN ('accepted', 'rejected', 'failed') THEN NULL ELSE 1 END) VIRTUAL",
            "CREATE UNIQUE INDEX sii_iecvs_period_unique ON sii_iecvs \
             (issuer_num, issuer_vd, type, period, in_flight)",
        ],
    };

    for statement in statements {
        tx.query(*statement).statement().await?;
    }

    Ok(())
}
