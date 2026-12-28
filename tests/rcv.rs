//! Reading the RCV export and reconciling it.

mod common;

use laracrust_dte::events::{DteAltered, DteOrphaned, DteUnregistered, TrackedDocument};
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

/// An invoice of ours, with the given folio, status, date and amount of 1000.
async fn issued(folio: u32, status: DteStatus, date: &str, issuer: &str) -> laravel::Result<i64> {
    let mut dte = SiiDte::factory().invoice().create().await?;
    update!(dte {
        issuer: common::rut(issuer),
        receiver: common::rut("11111111-1"),
        folio: Some(folio),
        amount_total: 1000_i64,
        status,
        issued_on: Some(date.parse::<Date>()?),
    })
    .await?;

    Ok(dte.id)
}

const SALES: &str = "Nro;Tipo Doc;Tipo Venta;Rut cliente;Folio;Fecha Docto;Monto total\n";

#[laravel::test(app = app)]
async fn only_sent_documents_of_the_company_and_period_are_orphans(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2023-04-15T12:00:00Z".parse::<Timestamp>()?);
    for (folio, status, date, issuer) in [
        (1, DteStatus::Sent, "2023-03-20", "76123456-0"),
        (2, DteStatus::Sent, "2023-02-20", "76123456-0"),
        (3, DteStatus::Sent, "2023-04-01", "76123456-0"),
        (4, DteStatus::Draft, "2023-03-20", "76123456-0"),
        (5, DteStatus::Outbox, "2023-03-20", "76123456-0"),
        (6, DteStatus::Accepted, "2023-03-20", "76123456-0"),
        (7, DteStatus::Rejected, "2023-03-20", "76123456-0"),
        (8, DteStatus::Sent, "2023-03-20", "99999999-9"),
    ] {
        issued(folio, status, date, issuer).await?;
    }
    let events = event::fake();
    let sync = |period| sync_rcv(SALES.as_bytes(), RcvType::Sales, Some(company()), period);

    // Without a period and without rows there is nothing to bound the search.
    assert_eq!(sync(None).await?, RcvReport::default());

    // The window of March stays open until the 10th of April.
    app.travel_to("2023-04-05T12:00:00Z".parse::<Timestamp>()?);
    assert_eq!(sync(Some("2023-03")).await?.orphans, 0);

    app.travel_to("2023-04-15T12:00:00Z".parse::<Timestamp>()?);
    assert_eq!(sync(Some("2023-03")).await?.orphans, 1);
    events.assert_dispatched_where::<DteOrphaned>(
        |event| matches!(&event.model, TrackedDocument::Issued(dte) if dte.folio == Some(1)),
    );
    assert_eq!(
        SiiDte::query()
            .filter(SiiDte::status.eq(DteStatus::Sent))
            .count()
            .await?,
        4
    );

    Ok(())
}

#[laravel::test(app = app)]
async fn received_documents_are_orphaned_by_reception_date(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2023-04-15T12:00:00Z".parse::<Timestamp>()?);
    // Issued in February, received in March: it belongs to March.
    let mut late = inbound(1, InboundDteStatus::Received).await?;
    update!(late {
        issued_on: "2023-02-27".parse::<Date>()?,
        received_at: Some("2023-03-03T15:00:00Z".parse::<Timestamp>()?),
    })
    .await?;
    for (folio, status) in [
        (2, InboundDteStatus::PhantomPending),
        (3, InboundDteStatus::Forged),
    ] {
        let mut ignored = inbound(folio, status).await?;
        update!(ignored {
            issued_on: "2023-03-20".parse::<Date>()?,
        })
        .await?;
    }

    let report = sync_rcv(
        PURCHASES.as_bytes(),
        RcvType::Purchases,
        Some(company()),
        Some("2023-03"),
    )
    .await?;

    assert_eq!(report.orphans, 1);

    Ok(())
}

#[laravel::test(app = app)]
async fn disagreements_are_reported_without_writing(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-01-20T12:00:00Z".parse::<Timestamp>()?);
    let draft = issued(1, DteStatus::Draft, "2026-01-05", "76123456-0").await?;
    let sent = issued(2, DteStatus::Sent, "2026-01-05", "76123456-0").await?;
    let confirmed = issued(3, DteStatus::Sent, "2026-01-05", "76123456-0").await?;
    issued(4, DteStatus::Sent, "2026-01-05", "99999999-9").await?;
    let export = format!(
        "{SALES}1;33;G;11111111-1;1;05-01-2026;1000\n\
         2;33;G;11111111-1;2;05-01-2026;1190,0\n\
         3;33;G;11111111-1;3;05-01-2026;999,6\n\
         4;33;G;11111111-1;4;05-01-2026;1000\n"
    );
    let events = event::fake();

    let report = sync_rcv(export.as_bytes(), RcvType::Sales, Some(company()), None).await?;

    // The document of another company is not ours, so its row is unregistered.
    assert_eq!(
        (report.matched, report.discrepancies, report.phantoms),
        (1, 2, 1)
    );
    events.assert_dispatched_where::<DteUnregistered>(|event| event.record.folio == 4);
    events.assert_dispatched_where::<DteAltered>(|event| {
        event.record.amount_total == 1190
            && matches!(&event.model, TrackedDocument::Issued(dte) if dte.amount_total == 1000)
    });
    assert_eq!(SiiDte::find_or_fail(draft).await?.status, DteStatus::Draft);
    assert_eq!(SiiDte::find_or_fail(sent).await?.status, DteStatus::Sent);
    let confirmed = SiiDte::find_or_fail(confirmed).await?;
    assert_eq!(confirmed.status, DteStatus::Accepted);
    assert!(confirmed.acknowledged_at.is_none());

    Ok(())
}

#[laravel::test(app = app)]
async fn phantom_purchases_follow_the_dates_of_the_export(app: Application) -> laravel::Result<()> {
    app.travel_to("2023-03-20T12:00:00Z".parse::<Timestamp>()?);
    let matched = inbound(9, InboundDteStatus::Received).await?;
    let export = format!(
        "{PURCHASES}1;33;G;11111111-1;V;1000;;07-03-2023;C;500\n\
         2;39;G;11111111-1;V;1001;07-03-2023;07-03-2023;;500\n\
         3;33;G;11111111-1;V;1002;;;;500\n\
         4;33;G;11111111-1;V;9;05-01-2026;;05-01-2026;1000\n"
    );

    let report = sync_rcv(export.as_bytes(), RcvType::Purchases, Some(company()), None).await?;

    // A receipt cannot be claimed and a row without dates cannot be placed.
    assert_eq!((report.phantoms, report.skipped, report.matched), (1, 2, 1));
    let phantom = SiiInboundDocument::query()
        .filter(SiiInboundDocument::folio.eq(1000_u32))
        .first_or_fail()
        .await?;
    assert_eq!(phantom.status, InboundDteStatus::PhantomPending);
    assert_eq!(phantom.issued_on, "2023-03-07".parse::<Date>()?);
    assert!(phantom.received_at.is_some());
    // Matching the register is not a commercial decision.
    let matched = SiiInboundDocument::find_or_fail(matched.id).await?;
    assert!(matched.claim_status.is_none() && matched.claimed_at.is_none());

    Ok(())
}

#[laravel::test(app = app)]
async fn a_forged_row_does_not_hide_a_registered_purchase(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-01-11T12:00:00Z".parse::<Timestamp>()?);
    let planted = inbound(10, InboundDteStatus::Forged).await?;
    let export = [PURCHASES.to_owned(), row(33, 10, "500", "07-01-2026")].concat();

    let report = sync_rcv(export.as_bytes(), RcvType::Purchases, Some(company()), None).await?;

    assert_eq!(
        (report.phantoms, report.matched, report.discrepancies),
        (1, 0, 0)
    );
    let stored = SiiInboundDocument::find_or_fail(planted.id).await?;
    assert_eq!(stored.status, InboundDteStatus::PhantomPending);
    assert_eq!(stored.amount_total, 500);
    assert!(stored.sii_interchange_log_id.is_none() && stored.received_at.is_some());

    Ok(())
}
