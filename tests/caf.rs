//! Parsing, storage, allocation and annulment of CAF files.

mod common;

#[cfg(feature = "sqlite")]
use std::sync::Arc;

use laracrust_dte::caf::{self, CafData, FolioRange, MAX_ALLOCATE_ATTEMPTS};
use laracrust_dte::events::{CafDepleted, CafFoliosAnnuled, CafFoliosRestored, CafLoaded};
use laracrust_dte::models::SiiCaf;
use laracrust_dte::{DteError, DteType, Rut};
use laravel::db::Json;
use laravel::event;
use laravel::model::{create, update};
use laravel::prelude::*;
#[cfg(feature = "sqlite")]
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

/// The certification CAF of the PHP package's test stubs: RUT 11111111-1, folios 1 to 200.
const STUB: &str = include_str!("fixtures/static/autorizacion33.xml");

fn app() -> Application {
    common::configure().refresh_database().create()
}

/// An application on a file database with ten connections, so that allocations really overlap.
///
/// The file is in the temporary directory, usually held in memory: turning a new database into WAL
/// mode flushes it to disk before `synchronous=off` applies, and on a disk busy with builds that
/// flush outlasted the 30 seconds a connection may take to open.
#[cfg(feature = "sqlite")]
fn concurrent_app() -> Application {
    let path = std::env::temp_dir()
        .join(format!("dte-caf-concurrency-{}.sqlite", std::process::id()))
        .display()
        .to_string();

    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{path}{suffix}"));
    }

    common::configure()
        .with_envs([
            (
                "DATABASE_URL",
                format!(
                    "sqlite://{path}?mode=rwc&journal_mode=wal&synchronous=off&busy_timeout=30000"
                ),
            ),
            ("DB_MAX_CONNECTIONS", "10".to_owned()),
        ])
        .create()
}

fn issuer() -> Rut {
    Rut::from_num(11_111_111)
}

fn error_of(error: &laravel::Error) -> &DteError {
    error.downcast_ref::<DteError>().expect("a DteError")
}

/// An invoice CAF of folios 10 to 20 whose next folio is `current`.
async fn range(current: u32, annulled: &[[u32; 2]]) -> laravel::Result<SiiCaf> {
    create!(SiiCaf::factory() {
        folio_from: 10_u32,
        folio_to: 20_u32,
        folio_current: current,
        folio_annuled: Some(Json(annulled.to_vec())),
    })
    .await
}

async fn take(caf: &SiiCaf) -> laravel::Result<u32> {
    caf::allocate(&caf.issuer, DteType::Invoice, async |_, folio| Ok(folio)).await
}

fn annulled(caf: &SiiCaf) -> Vec<[u32; 2]> {
    caf.folio_annuled
        .as_ref()
        .map(|json| json.0.clone())
        .unwrap_or_default()
}

fn parse_error(xml: &str) -> String {
    CafData::parse(xml)
        .expect_err("the CAF is broken")
        .to_string()
}

#[test]
fn a_caf_is_read_with_its_range_issuer_date_and_keys() {
    let data = CafData::parse(STUB).unwrap();

    assert_eq!(data.issuer, issuer());
    assert_eq!(data.document_type, DteType::Invoice);
    assert_eq!((data.folio_from, data.folio_to), (1, 200));
    assert_eq!(data.authorized_on.to_string(), "2020-05-31");
    assert!(
        data.private_key
            .starts_with("-----BEGIN RSA PRIVATE KEY-----")
    );
    assert!(data.signature.starts_with("s8jKW4d5"));
    assert_eq!(data.xml, STUB);
    assert!(!format!("{data:?}").contains("PRIVATE"));
}

#[test]
fn a_bare_caf_wrapper_cdata_and_a_key_without_armor_are_accepted() {
    let wrapped = STUB
        .replace("<AUTORIZACION>", "<CAF>")
        .replace("</AUTORIZACION>", "</CAF>");
    assert_eq!(CafData::parse(&wrapped).unwrap().folio_to, 200);

    let cdata = STUB
        .replace("<RSASK>", "<RSASK><![CDATA[")
        .replace("</RSASK>", "]]></RSASK>");
    assert!(CafData::parse(&cdata).is_ok());

    let bare = STUB
        .replace("-----BEGIN RSA PRIVATE KEY-----", "")
        .replace("-----END RSA PRIVATE KEY-----", "");
    assert!(CafData::parse(&bare).is_ok());
}

#[test]
fn a_latin1_file_is_decoded_by_its_declaration() {
    let xml = format!("<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n{STUB}")
        .replace("EJEMPLO S.A.", "A\u{d1}O S.A.");
    let bytes: Vec<u8> = xml.chars().map(|c| c as u8).collect();

    let decoded = CafData::decode(&bytes).unwrap();

    assert_eq!(decoded, xml);
    assert!(CafData::parse(&decoded).is_ok());
}

#[test]
fn each_broken_rule_has_its_own_message() {
    let cases = [
        (
            "<TD>33</TD>",
            "<TD>999</TD>",
            "The CAF document type is not supported.",
        ),
        (
            "<H>200</H>",
            "<H>0</H>",
            "The CAF element [.//DA/RNG/H] is missing.",
        ),
        ("<D>1</D>", "<D>300</D>", "The CAF folio range is invalid."),
        (
            "<D>1</D>",
            "<D>abc</D>",
            "The CAF element [.//DA/RNG/D] must be a positive integer.",
        ),
        (
            "2020-05-31",
            "31-05-2020",
            "The CAF element [.//DA/FA] must use YYYY-MM-DD format.",
        ),
        (
            "2020-05-31",
            "2026-02-30",
            "The CAF element [.//DA/FA] must use YYYY-MM-DD format.",
        ),
        (
            "<M>0a4O",
            "<M>**4O",
            "The CAF RSA public-key modulus is not valid Base64.",
        ),
        (
            "MIIBOwIBAAJB",
            "MIIBOwIBAAJC",
            "The CAF RSA private key is invalid.",
        ),
    ];

    for (from, to, message) in cases {
        assert_eq!(parse_error(&STUB.replacen(from, to, 1)), message);
    }

    let unsigned = without(STUB, "<FRMA", "</FRMA>");
    assert_eq!(
        parse_error(&unsigned),
        "The CAF element [.//FRMA] is missing."
    );
    assert_eq!(
        parse_error("<AUTORIZACION/>"),
        "The XML document does not contain a CAF node."
    );
    assert!(CafData::parse("<AUTORIZACION>").is_err());
}

/// Cuts everything from `start` through `end`.
fn without(text: &str, start: &str, end: &str) -> String {
    let from = text.find(start).unwrap();
    let to = text.find(end).unwrap() + end.len();

    format!("{}{}", &text[..from], &text[to..])
}

#[test]
fn a_private_key_of_another_public_key_is_refused() {
    let other = STUB.replace("<E>Aw==</E>", "<E>AQAB</E>");

    assert_eq!(
        parse_error(&other),
        "The CAF RSA private key does not match its public key."
    );
}

#[laravel::test(app = app)]
async fn storing_saves_the_row_and_announces_it(_app: Application) -> laravel::Result<()> {
    let events = event::fake();

    let caf = caf::store(STUB).await?;

    assert_eq!(caf.issuer, issuer());
    assert_eq!(caf.document_type, 33);
    assert_eq!(
        (caf.folio_from, caf.folio_to, caf.folio_current),
        (1, 200, 1)
    );
    assert_eq!(caf.authorized_on.to_string(), "2020-05-31");
    assert_eq!(caf.expires_on, None);
    assert_eq!(SiiCaf::find_or_fail(caf.id).await?.xml.0, STUB);
    events.assert_dispatched_times::<CafLoaded>(1);

    Ok(())
}

#[laravel::test(app = app)]
async fn storing_a_file_reads_it_and_a_missing_file_is_an_error(
    _app: Application,
) -> laravel::Result<()> {
    let stub = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/static/autorizacion33.xml");

    assert_eq!(caf::store_file(stub).await?.folio_to, 200);

    let error = caf::store_file("/does/not/exist.xml")
        .await
        .expect_err("no file");

    assert!(matches!(error_of(&error), DteError::InvalidCaf(message)
        if message == "Unable to read the CAF file at [/does/not/exist.xml]."));

    Ok(())
}

#[laravel::test(app = app)]
async fn folios_are_allocated_in_order_and_reach_the_callback(
    _app: Application,
) -> laravel::Result<()> {
    let caf = range(10, &[]).await?;

    let selected = caf::allocate(&caf.issuer, DteType::Invoice, async |found, folio| {
        Ok((found.id, folio))
    })
    .await?;

    assert_eq!(selected, (caf.id, 10));
    assert_eq!(take(&caf).await?, 11);
    assert_eq!(SiiCaf::find_or_fail(caf.id).await?.folio_current, 12);

    Ok(())
}

#[laravel::test(app = app)]
async fn a_failing_callback_does_not_consume_the_folio(_app: Application) -> laravel::Result<()> {
    let caf = range(10, &[]).await?;

    let error = caf::allocate(
        &caf.issuer,
        DteType::Invoice,
        async |_, _| -> laravel::Result<()> { Err(DteError::MissingPayload.into()) },
    )
    .await
    .expect_err("the callback fails");

    assert_eq!(error_of(&error), &DteError::MissingPayload);
    assert_eq!(SiiCaf::find_or_fail(caf.id).await?.folio_current, 10);

    Ok(())
}

#[laravel::test(app = app)]
async fn allocation_skips_annulled_folios(_app: Application) -> laravel::Result<()> {
    let mut caf = range(10, &[]).await?;
    caf.annul_folios(&[10.into(), 12.into(), (14, 16).into()], "damaged")
        .await?;

    for expected in [11, 13, 17, 18] {
        assert_eq!(take(&caf).await?, expected);
    }

    Ok(())
}

#[laravel::test(app = app)]
async fn used_up_expired_and_missing_cafs_deplete(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let used = range(21, &[]).await?;
    let expired = create!(SiiCaf::factory() {
        expires_on: Some(laravel::time::today().saturating_sub(5.days())),
    })
    .await?;

    for caf in [&used, &expired] {
        let error = take(caf).await.expect_err("nothing to hand out");

        assert_eq!(
            error_of(&error).to_string(),
            format!(
                "No CAF folios available for the issuer [{}] and document type [33].",
                caf.issuer
            )
        );
    }

    events.assert_dispatched_times::<CafDepleted>(2);

    Ok(())
}

#[laravel::test(app = app)]
async fn a_caf_with_only_annulled_folios_is_flagged_and_the_next_one_serves(
    _app: Application,
) -> laravel::Result<()> {
    let first = range(10, &[[10, 20]]).await?;
    let second = create!(SiiCaf::factory() {
        issuer: first.issuer.clone(),
        folio_from: 21_u32,
        folio_to: 30_u32,
        folio_current: 21_u32,
    })
    .await?;

    assert_eq!(take(&first).await?, 21);
    assert!(SiiCaf::find_or_fail(first.id).await?.depleted_at.is_some());
    assert_eq!(SiiCaf::find_or_fail(second.id).await?.folio_current, 22);

    Ok(())
}

#[laravel::test(app = app)]
async fn allocation_gives_up_after_too_many_empty_cafs(_app: Application) -> laravel::Result<()> {
    let rut = issuer();

    for offset in 0..MAX_ALLOCATE_ATTEMPTS + 2 {
        create!(SiiCaf::factory() {
            issuer: rut.clone(),
            folio_from: 10 + offset,
            folio_to: 10 + offset,
            folio_current: 10 + offset,
            folio_annuled: Some(Json(vec![[10 + offset, 10 + offset]])),
        })
        .await?;
    }

    let error = caf::allocate(&rut, DteType::Invoice, async |_, folio| Ok(folio))
        .await
        .expect_err("every CAF looked at is empty");

    assert_eq!(
        error_of(&error).to_string(),
        format!("Unable to allocate a folio issuer [{rut}] and document type [33].")
    );

    Ok(())
}

#[cfg(feature = "sqlite")]
#[laravel::test(app = concurrent_app)]
async fn fifty_concurrent_allocations_give_fifty_folios_without_gaps(
    app: Application,
) -> laravel::Result<()> {
    app.command("migrate --force").await.assert_successful();
    let events = event::fake();
    let caf = create!(SiiCaf::factory() {
        issuer: issuer(),
        folio_from: 1_u32,
        folio_to: 50_u32,
        folio_current: 1_u32,
    })
    .await?;
    let rut = Arc::new(caf.issuer.clone());

    // One more than the range holds.
    let tasks: Vec<_> = (0..51)
        .map(|_| {
            let rut = Arc::clone(&rut);

            laravel::task::spawn(async move {
                caf::allocate(&rut, DteType::Invoice, async |_, folio| Ok(folio)).await
            })
        })
        .collect();
    let mut folios = Vec::new();
    let mut refused = 0;

    for task in tasks {
        match task.await? {
            Ok(folio) => folios.push(folio),
            Err(error) => {
                assert!(matches!(error_of(&error), DteError::CafDepleted(_)));
                refused += 1;
            }
        }
    }

    folios.sort_unstable();
    assert_eq!(folios, (1..=50).collect::<Vec<u32>>());
    assert_eq!(refused, 1);
    assert_eq!(SiiCaf::find_or_fail(caf.id).await?.folio_current, 51);
    events.assert_dispatched_times::<CafDepleted>(1);

    Ok(())
}

#[laravel::test(app = app)]
async fn annulment_is_persisted_and_announced(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let mut caf = range(10, &[]).await?;

    caf.annul_folios(&[10.into(), 12.into(), (14, 16).into()], "damaged")
        .await?;

    assert!(caf.folios().is_annulled(15));
    let stored = SiiCaf::find_or_fail(caf.id).await?;
    assert_eq!(annulled(&stored), [[10, 10], [12, 12], [14, 16]]);
    assert_eq!(stored.folio_current, 10);
    events
        .assert_dispatched_where::<CafFoliosAnnuled>(|event| event.folios == [10, 12, 14, 15, 16]);
    events.assert_not_dispatched::<CafDepleted>();

    Ok(())
}

#[laravel::test(app = app)]
async fn strict_annulment_is_all_or_nothing(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let mut caf = range(12, &[[15, 15]]).await?;
    let cases: [(&[FolioRange], DteError); 3] = [
        (
            &[FolioRange { from: 19, to: 25 }],
            DteError::FolioOutOfRange("The folio [21] is out of the CAF range.".to_owned()),
        ),
        (
            &[FolioRange { from: 10, to: 10 }],
            DteError::FolioAlreadyAllocated("The folio [10] was already allocated.".to_owned()),
        ),
        (
            &[FolioRange { from: 14, to: 15 }],
            DteError::FolioAlreadyAnnulled("The folio [15] was already annulled.".to_owned()),
        ),
    ];

    for (folios, expected) in cases {
        let error = caf.annul_folios(folios, "").await.expect_err("refused");

        assert_eq!(error_of(&error), &expected);
        assert_eq!(annulled(&SiiCaf::find_or_fail(caf.id).await?), [[15, 15]]);
    }

    events.assert_not_dispatched::<CafFoliosAnnuled>();
    caf.annul_used_folios(&[10.into()], "voided").await?;
    assert_eq!(annulled(&caf), [[10, 10], [15, 15]]);

    Ok(())
}

#[laravel::test(app = app)]
async fn annulling_what_is_left_depletes_and_restoring_brings_it_back(
    _app: Application,
) -> laravel::Result<()> {
    let events = event::fake();
    let mut caf = range(18, &[]).await?;

    caf.annul_folios(&[(18, 20).into()], "").await?;

    assert!(SiiCaf::find_or_fail(caf.id).await?.depleted_at.is_some());
    events.assert_dispatched_times::<CafDepleted>(1);

    caf.restore_folios(&[(19, 20).into()]).await?;

    let stored = SiiCaf::find_or_fail(caf.id).await?;
    assert_eq!(annulled(&stored), [[18, 18]]);
    assert_eq!(stored.depleted_at, None);
    events.assert_dispatched_where::<CafFoliosRestored>(|event| event.folios == [19, 20]);
    assert_eq!(take(&stored).await?, 19);

    Ok(())
}

#[laravel::test(app = app)]
async fn restoring_a_vanished_caf_fails(_app: Application) -> laravel::Result<()> {
    let mut caf = range(10, &[[10, 10]]).await?;
    SiiCaf::find_or_fail(caf.id).await?.delete().await?;

    assert!(caf.restore_folios(&[10.into()]).await.is_err());

    Ok(())
}

#[laravel::test(app = app)]
async fn the_manager_annuls_through_the_caf_that_covers_the_folios(
    _app: Application,
) -> laravel::Result<()> {
    let caf = range(12, &[]).await?;

    let found =
        caf::annul_folios(&caf.issuer, DteType::Invoice, "damaged", &[(15, 16).into()]).await?;

    assert_eq!(found.id, caf.id);
    assert_eq!(annulled(&found), [[15, 16]]);

    Ok(())
}

#[laravel::test(app = app)]
async fn the_manager_needs_one_caf_for_all_folios_and_at_least_one_folio(
    _app: Application,
) -> laravel::Result<()> {
    let mut first = range(10, &[]).await?;
    update!(first { folio_to: 15_u32 }).await?;
    create!(SiiCaf::factory() {
        issuer: first.issuer.clone(),
        folio_from: 16_u32,
        folio_to: 20_u32,
        folio_current: 16_u32,
    })
    .await?;

    let error = caf::annul_folios(&first.issuer, DteType::Invoice, "", &[15.into(), 16.into()])
        .await
        .expect_err("no single CAF covers both");

    assert_eq!(
        error_of(&error).to_string(),
        format!(
            "No CAF covers the issuer [{}] and document type [33] for the folios [15, 16].",
            first.issuer
        )
    );
    assert!(error_of(&error).is_folio_annulment());

    let error = caf::annul_folios(&first.issuer, DteType::Invoice, "", &[])
        .await
        .expect_err("nothing to annul");

    assert_eq!(error_of(&error).to_string(), "No folios given to annul.");

    Ok(())
}
