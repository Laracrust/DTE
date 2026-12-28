//! The migrations run and keep the database rules.

mod common;

use laracrust_dte::models::{SiiDte, SiiIecv};
use laracrust_dte::{IecvStatus, IecvType};
use laravel::db;
use laravel::model::create;
use laravel::prelude::*;

fn app() -> Application {
    common::configure().refresh_database().create()
}

#[laravel::test(app = app)]
async fn every_table_exists(_app: Application) -> laravel::Result<()> {
    for table in [
        "sii_cafs",
        "sii_dte_envelopes",
        "sii_iecvs",
        "sii_dtes",
        "sii_dte_payloads",
        "sii_dte_envelope_payloads",
        "sii_interchange_logs",
        "sii_inbound_documents",
        "sii_inbound_document_payloads",
        "sii_aec_cessions",
        "sii_dte_references",
    ] {
        let name = table.to_owned();
        let found = db::query!("SELECT COUNT(*) FROM sqlite_master WHERE name = {name}")
            .scalar::<i64>()
            .await?;

        assert_eq!(found, Some(1), "{table}");
    }

    Ok(())
}

#[laravel::test(app = app)]
async fn only_one_book_per_period_is_in_flight(_app: Application) -> laravel::Result<()> {
    let book = SiiIecv::factory().create().await?;
    let again = || {
        create!(SiiIecv {
            issuer: book.issuer.clone(),
            sender: book.sender.clone(),
            kind: IecvType::Sales,
            period: book.period.clone(),
            resolution_date: book.resolution_date,
            resolution_number: 1,
            status: IecvStatus::Pending,
        })
    };

    assert!(again().await.is_err());

    let mut book = SiiIecv::find_or_fail(book.id).await?;
    book.transition_to(IecvStatus::Accepted).await?;

    again().await?;

    Ok(())
}

#[laravel::test(app = app)]
async fn a_folio_is_unique_per_issuer_and_type(_app: Application) -> laravel::Result<()> {
    let dte = SiiDte::factory().create().await?;
    let copy = create!(SiiDte::factory() {
        issuer: dte.issuer.clone(),
        folio: dte.folio,
    })
    .await;

    assert!(copy.is_err());

    Ok(())
}
