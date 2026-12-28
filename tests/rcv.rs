//! Reading the RCV export and reconciling it.

mod common;

use laracrust_dte::events::{DteAltered, DteOrphaned, DteUnregistered};
use laracrust_dte::models::{SiiDte, SiiInboundDocument};
use laracrust_dte::rcv::RcvReader;
use laracrust_dte::{DteStatus, InboundDteStatus, RcvReport, RcvType, sync_rcv};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::{event, time::Timestamp};

const PURCHASES: &str = "Nro;Tipo Doc;Tipo Compra;RUT Proveedor;Razon Social;Folio;Fecha Docto;\
Fecha Recepcion;Fecha Acuse;Monto Total\n";

fn app() -> Application {
    common::configure().refresh_database().create()
}

fn company() -> laracrust_dte::Rut {
    common::rut("76123456-0")
}

fn row(kind: u8, folio: u32, amount: &str, issued: &str) -> String {
    format!("1;{kind};Del Giro;11111111-1;Vendor;{folio};{issued};{issued};A;{amount}\n")
}

#[test]
fn rows_are_read_from_latin1_and_quoted_text() {
    let mut export = b"\xef\xbb\xbf".to_vec();
    export.extend_from_slice(PURCHASES.as_bytes());
    export.extend_from_slice(
        b"1;33;Del Giro;11111111-1;\"Ni\xf1o; \"\"SA\"\"\n\";5;05-01-2026;C;P;1190,6\n\
          2;999;x;11111111-1;y;1;05-01-2026;;;1\n\n;Total;;;\n",
    );

    let records = RcvReader::new(export.as_slice(), RcvType::Purchases, company())
        .expect("a header")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows");

    assert_eq!(records.len(), 1);
    assert_eq!(records[0].folio, 5);
    assert_eq!(records[0].amount_total, 1191);
    assert_eq!(records[0].issued_on, "2026-01-05".parse().ok());
    assert_eq!(records[0].received_on, None);
    assert_eq!(records[0].receiver, company());
    assert!(
        RcvReader::new(&b""[..], RcvType::Sales, company())
            .expect("empty")
            .next()
            .is_none()
    );
}

async fn inbound(folio: u32, status: InboundDteStatus) -> laravel::Result<SiiInboundDocument> {
    create!(SiiInboundDocument {
        issuer: common::rut("11111111-1"),
        receiver: company(),
        document_type: 33_u8,
        folio,
        issued_on: "2026-01-05".parse::<Date>()?,
        amount_total: 1000_i64,
        status,
    })
    .await
}

#[laravel::test(app = app)]
async fn purchases_are_matched_recorded_and_orphaned(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-02-11T12:00:00Z".parse::<Timestamp>()?);
    inbound(1, InboundDteStatus::Received).await?;
    inbound(2, InboundDteStatus::Received).await?;
    inbound(3, InboundDteStatus::Received).await?;
    inbound(4, InboundDteStatus::Forged).await?;
    let export = [
        PURCHASES.to_owned(),
        row(33, 1, "1000", "05-01-2026"),
        row(33, 2, "999", "06-01-2026"),
        row(33, 10, "500", "07-01-2026"),
        row(61, 11, "500", "07-01-2026"),
    ]
    .concat();
    let events = event::fake();

    let report = sync_rcv(export.as_bytes(), RcvType::Purchases, Some(company()), None).await?;

    // Folio 2 is altered and folio 3 missing; both are absent from the matches.
    let expected = RcvReport {
        matched: 1,
        phantoms: 1,
        discrepancies: 1,
        orphans: 2,
        skipped: 1,
    };
    assert_eq!(report, expected);
    events.assert_dispatched::<DteAltered>();
    events.assert_dispatched_times::<DteOrphaned>(2);

    // Again: the phantom is found, not duplicated, and now matches.
    let again = sync_rcv(
        export.as_bytes(),
        RcvType::Purchases,
        Some(company()),
        Some("2026-01"),
    )
    .await?;
    assert_eq!((again.phantoms, again.matched), (0, 2));
    let phantoms = SiiInboundDocument::query()
        .filter(SiiInboundDocument::where_status(
            InboundDteStatus::PhantomPending,
        ))
        .count()
        .await?;
    assert_eq!(phantoms, 1);

    Ok(())
}

#[laravel::test(app = app)]
async fn sales_confirm_sent_documents_and_report_the_rest(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-02-05T12:00:00Z".parse::<Timestamp>()?);
    let mut ids = Vec::new();

    for (folio, status) in [
        (1_u32, DteStatus::Sent),
        (2, DteStatus::Draft),
        (3, DteStatus::Sent),
    ] {
        let mut dte = SiiDte::factory().invoice().create().await?;
        update!(dte {
            issuer: company(),
            receiver: common::rut("11111111-1"),
            folio: Some(folio),
            amount_total: 1000_i64,
            status,
            issued_on: Some("2026-01-05".parse::<Date>()?),
        })
        .await?;
        ids.push(dte.id);
    }
    let export = "Nro;Tipo Doc;Tipo Venta;Rut cliente;Folio;Fecha Docto;Monto total\n\
                  1;33;Del Giro;11111111-1;1;05-01-2026;1000\n\
                  2;33;Del Giro;11111111-1;2;05-01-2026;1000\n\
                  3;33;Del Giro;11111111-1;9;05-01-2026;1000\n";
    let events = event::fake();

    // The 10th of February has not passed, so nothing is orphaned yet.
    let report = sync_rcv(export.as_bytes(), RcvType::Sales, Some(company()), None).await?;

    let expected = RcvReport {
        matched: 1,
        phantoms: 1,
        discrepancies: 1,
        ..RcvReport::default()
    };
    assert_eq!(report, expected);
    assert_eq!(
        SiiDte::find_or_fail(ids[0]).await?.status,
        DteStatus::Accepted
    );
    events.assert_dispatched::<DteUnregistered>();

    app.travel_to("2026-02-11T12:00:00Z".parse::<Timestamp>()?);
    let late = sync_rcv(export.as_bytes(), RcvType::Sales, Some(company()), None).await?;
    assert_eq!(late.orphans, 1);

    Ok(())
}

#[laravel::test(app = app)]
async fn a_bad_period_or_no_issuer_is_refused(_app: Application) -> laravel::Result<()> {
    for period in ["2026-13", "2026-1", "x"] {
        let outcome = sync_rcv(&b""[..], RcvType::Sales, Some(company()), Some(period)).await;

        assert!(outcome.is_err(), "{period}");
    }
    assert!(
        sync_rcv(&b""[..], RcvType::Sales, None, None)
            .await
            .is_err()
    );

    Ok(())
}
