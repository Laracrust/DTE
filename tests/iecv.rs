//! Purchase and sales books: XML, filing, polling and commands.

mod common;

#[path = "common/documents.rs"]
mod documents;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use laracrust_dte::contracts::{CertificateResolver, TokenProvider};
use laracrust_dte::data::Token;
use laracrust_dte::encoding::{from_latin1, to_latin1};
use laracrust_dte::events::{IecvAccepted, IecvRejected, IecvSent};
use laracrust_dte::iecv::{IecvBook, IecvPurchaseData};
use laracrust_dte::jobs::PollIecvTrackIdJob;
use laracrust_dte::models::{SiiDte, SiiIecv};
use laracrust_dte::xml::{XmlDocument, verify};
use laracrust_dte::{DigitalCertificate, DteConfig, DteError, DteType, IecvStatus, IecvType, Rut};
use laravel::Application;
use laravel::event;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, FakeResponse};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::MakesConsoleRequests;
use laravel::time::ToSpan;
use laravel::time::civil::Date;
use serde_json::{Value, json};

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path)
}

fn company() -> Rut {
    Rut::from_num(11_111_111)
}

struct Certificate;

#[async_trait]
impl CertificateResolver for Certificate {
    async fn certificate(&self, _rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        let bytes = fs::read(fixture("static/user_password_is_password.pfx"))?;

        Ok(Some(DigitalCertificate::from_pkcs12(&bytes, "password")?))
    }
}

struct Tokens;

#[async_trait]
impl TokenProvider for Tokens {
    async fn token(&self, _issuer: &Rut, _base_url: Option<&str>) -> laravel::Result<Token> {
        Ok(Token::new("TOKEN", i64::MAX))
    }

    async fn refresh(&self, issuer: &Rut, base_url: Option<&str>) -> laravel::Result<Token> {
        self.token(issuer, base_url).await
    }
}

/// An application that talks to the certification hosts, which the tests fake.
fn certification() -> Application {
    certification_builder().create()
}

fn certification_builder() -> ApplicationBuilder {
    common::configure()
        .refresh_database()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.company = Some(laracrust_dte::CompanyData::new(documents::golden_issuer()));
        })
        .with_services(|app| {
            app.singleton_as(async |_app| Ok(Arc::new(Tokens) as Arc<dyn TokenProvider>));
            app.singleton_as(
                async |_app| Ok(Arc::new(Certificate) as Arc<dyn CertificateResolver>),
            );
        })
}

fn database() -> Application {
    common::configure().refresh_database().create()
}

/// The text without the values that change when the signed content does.
fn unsigned(xml: &str) -> &str {
    &xml[..xml.find("<Signature").expect("a signature")]
}

/// Validates a signed book against the complete SII schema, which the package does not bundle.
fn assert_valid_signed_book(xml: &str, name: &str) {
    let directory =
        std::env::temp_dir().join(format!("laracrust-dte-iecv-{}-{name}", std::process::id()));
    fs::create_dir_all(&directory).expect("a directory");

    for entry in fs::read_dir(fixture("")).expect("the fixtures") {
        let path = entry.expect("an entry").path();

        if path.extension().is_some_and(|extension| extension == "xsd") {
            let bytes = fs::read(&path).expect("a schema");
            let text = if from_latin1(&bytes[..100]).contains("ISO-8859-1") {
                from_latin1(&bytes).replacen("ISO-8859-1", "UTF-8", 1)
            } else {
                String::from_utf8(bytes).expect("a UTF-8 schema")
            };
            fs::write(directory.join(path.file_name().expect("a name")), text).expect("written");
        }
    }

    let schema = directory.join("LibroCV_v10.xsd");
    let text = fs::read_to_string(&schema).expect("the schema");
    let parsed = uppsala::parse(&text).expect("a schema");
    let validator = uppsala::XsdValidator::from_schema_with_base_path(&parsed, Some(&schema))
        .expect("a compiled schema");
    let body = &xml[xml.find("?>").expect("a declaration") + 2..];
    let errors: Vec<String> = validator
        .validate(&uppsala::parse(body).expect("a document"))
        .into_iter()
        .map(|error| error.message)
        .collect();
    fs::remove_dir_all(&directory).expect("removed");

    assert!(errors.is_empty(), "{name}: {errors:?}");
}

fn book_of(input: &Value) -> IecvBook {
    let mut book = IecvBook::new(company(), input["period"].as_str().expect("a period"))
        .sender(company())
        .resolution_date("2020-07-31".parse().expect("a date"))
        .resolution_number(0);

    if let Some(factor) = input["properties"]["FctProp"].as_f64() {
        book = book.common_iva_factor(factor);
    }

    book
}

fn purchase(row: &Value) -> IecvPurchaseData {
    let number = |key: &str| row[key].as_i64().unwrap_or_default();
    let flag = |key: &str| row[key].as_bool().unwrap_or_default();
    let mut entry = IecvPurchaseData::new(
        number("document_type") as u32,
        number("folio") as u64,
        row["issued_on"]
            .as_str()
            .expect("a date")
            .parse()
            .expect("a date"),
        Rut::parse(row["issuer_rut"].as_str().expect("a RUT")).expect("a RUT"),
    );
    entry.amount_net = number("amount_net");
    entry.amount_exempt = number("amount_exempt");
    entry.iva_common_use = flag("iva_common_use");
    entry.no_cost = flag("no_cost");
    entry.iva_retained_total = flag("iva_retained_total");
    entry.reference_type = row["reference_type"].as_u64().map(|kind| kind as u32);
    entry.reference_folio = row["reference_folio"].as_u64();

    entry
}

fn golden(case: &str) -> (Value, String) {
    let directory = fixture("golden/iecv").join(case);
    let input = serde_json::from_slice(&fs::read(directory.join("input.json")).expect("input"))
        .expect("JSON");
    let xml = from_latin1(&fs::read(directory.join("document.xml")).expect("golden"));

    (input, xml)
}

#[laravel::test(app = documents::app)]
async fn purchase_books_equal_the_goldens(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    for case in [
        "purchases",
        "purchases_common_use",
        "purchases_common_use_no_factor",
    ] {
        let (input, expected) = golden(case);
        let entries: Vec<_> = input["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(purchase)
            .collect();

        let xml = book_of(&input).purchases_xml(&entries).await?;

        assert_eq!(from_latin1(&to_latin1(&xml)), expected, "{case}");
        assert_valid_signed_book(&xml, case);
    }

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn sales_books_equal_the_goldens(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    for case in ["sales", "sales_common_use"] {
        documents::reset().await?;
        let (input, expected) = golden(case);
        let mut dtes = Vec::new();

        for document in input["documents"].as_array().expect("documents") {
            let name = document["case"].as_str().expect("a case");
            let dte = documents::compile(&documents::read_json(name, "input.json")).await?;
            assert_eq!(dte.folio.map(Value::from), Some(document["folio"].clone()));
            dtes.push(SiiDte::find_or_fail(dte.id).await?);
        }

        let xml = book_of(&input).sales_xml(&dtes).await?;

        if case == "sales_common_use" {
            // PHP keeps the amounts `rebuild_invoice` had before its rebuild in the ledger
            // columns, and files them; the signed XML of that document states these.
            let mut fixed = unsigned(&expected).to_owned();

            for (stale, current) in [
                ("<TotMntNeto>265651<", "<TotMntNeto>269451<"),
                ("<TotIVAUsoComun>25775<", "<TotIVAUsoComun>26497<"),
                ("<TotCredIVAUsoComun>15465<", "<TotCredIVAUsoComun>15898<"),
                ("<TotMntTotal>326124<", "<TotMntTotal>330646<"),
                (
                    "<MntNeto>5671</MntNeto><IVAUsoComun>1077</IVAUsoComun><MntTotal>16748<",
                    "<MntNeto>9471</MntNeto><IVAUsoComun>1799</IVAUsoComun><MntTotal>21270<",
                ),
            ] {
                assert!(fixed.contains(stale), "{stale}");
                fixed = fixed.replace(stale, current);
            }

            assert_eq!(unsigned(&xml), fixed, "{case}");
            verify(&XmlDocument::parse(&xml)?, Some("LibroVENTA_202009"))
                .expect("the signature verifies");
        } else {
            assert_eq!(from_latin1(&to_latin1(&xml)), expected, "{case}");
        }
        assert_valid_signed_book(&xml, case);
    }

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn the_forms_php_gets_wrong_are_valid(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let dte = documents::compile(&documents::read_json("additional_tax", "input.json")).await?;
    let dte = SiiDte::find_or_fail(dte.id).await?;
    let book = IecvBook::new(company(), "2020-09");

    // PHP omits the `TasaImp` of an additional tax.
    let sales = book.sales_xml(&[dte]).await?;
    assert!(
        sales.contains("<TotOtrosImp><CodImp>25</CodImp><TotMntImp>3280</TotMntImp></TotOtrosImp>")
    );
    assert!(sales.contains(
        "<OtrosImp><CodImp>25</CodImp><TasaImp>20.50</TasaImp><MntImp>3280</MntImp></OtrosImp>"
    ));
    assert_valid_signed_book(&sales, "taxes");

    // PHP writes `FolioRef`, which no schema has.
    let mut entry = IecvPurchaseData::new(61, 3, "2020-09-12".parse()?, Rut::from_num(76_192_083));
    entry.amount_net = 10_000;
    entry.reference_type = Some(33);
    entry.reference_folio = Some(99);
    let mut common_use =
        IecvPurchaseData::new(61, 4, "2020-09-12".parse()?, Rut::from_num(76_192_083));
    common_use.amount_net = 100;
    common_use.iva_common_use = true;
    let purchases = book.purchases_xml(&[entry, common_use]).await?;
    assert!(purchases.contains("<TpoDocRef>33</TpoDocRef><FolioDocRef>99</FolioDocRef>"));
    // PHP would count both entries as common use.
    assert!(
        purchases
            .contains("<TotOpIVAUsoComun>1</TotOpIVAUsoComun><TotIVAUsoComun>19</TotIVAUsoComun>")
    );
    assert_valid_signed_book(&purchases, "references");

    let parsed = XmlDocument::parse(&purchases)?;
    verify(&parsed, Some("LibroCOMPRA_202009")).expect("the signature verifies");

    Ok(())
}

async fn document(issued_on: &str, folio: u32) -> laravel::Result<SiiDte> {
    create!(SiiDte {
        issuer: company(),
        receiver: Rut::from_num(77_777_777),
        document_type: DteType::Invoice.code() as u8,
        folio: Some(folio),
        issued_on: Some(issued_on.parse::<Date>()?),
        amount_net: 1_000,
        amount_taxes: 190,
        amount_total: 1_190,
        status: laracrust_dte::DteStatus::Accepted,
    })
    .await
}

fn filed(result: laravel::Result<SiiIecv>) -> String {
    let error = result.expect_err("a refusal");

    assert!(
        matches!(
            error.downcast_ref::<DteError>(),
            Some(DteError::BookFiled(_))
        ),
        "{error}"
    );

    error.to_string()
}

async fn mark(book: &SiiIecv, status: IecvStatus) -> laravel::Result<()> {
    update!(SiiIecv::query().filter(SiiIecv::id.eq(book.id)) { status: status }).await?;

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn filing_links_the_documents_and_closes_the_period(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let queue = queue::fake();
    let events = event::fake();
    let dte = document("2020-09-10", 1).await?;
    let book = IecvBook::new(company(), "2020-09");

    let sent = book.send_sales(std::slice::from_ref(&dte)).await?;

    assert_eq!(sent.status, IecvStatus::Uploaded);
    assert_eq!(sent.kind, IecvType::Sales);
    assert!(
        sent.track_id
            .as_deref()
            .unwrap_or_default()
            .starts_with("fake-iecv-track-id-")
    );
    assert!(sent.uploaded_at.is_some() && sent.poll_at.is_some());
    assert_eq!(sent.resolution_number, 0);
    assert_eq!(sent.resolution_date.to_string(), "2020-07-31");
    assert_eq!(
        SiiDte::find_or_fail(dte.id).await?.sii_iecv_id,
        Some(sent.id)
    );
    queue.assert_pushed_times::<PollIecvTrackIdJob>(1);
    events.assert_dispatched_times::<IecvSent>(1);

    assert!(
        filed(book.send_sales(std::slice::from_ref(&dte)).await).contains("already filed in book")
    );

    mark(&sent, IecvStatus::Accepted).await?;
    let fresh = document("2020-09-11", 2).await?;
    assert!(
        filed(book.send_sales(std::slice::from_ref(&fresh)).await)
            .contains("already filed in book")
    );
    let booked = SiiDte::find_or_fail(dte.id).await?;
    let other = IecvBook::new(company(), "2020-10");
    assert!(filed(other.send_sales(&[booked]).await).contains("cannot be filed again"));

    // A purchases book of the same month is its own period, and a failed book leaves it open.
    app.travel(1_i64.seconds());
    let mut entry = IecvPurchaseData::new(33, 7, "2020-09-10".parse()?, company());
    entry.amount_net = 1_000;
    let purchases = book.send_purchases(std::slice::from_ref(&entry)).await?;
    // An own sale stays in the sales book it is in.
    assert_eq!(
        SiiDte::find_or_fail(dte.id).await?.sii_iecv_id,
        Some(sent.id)
    );
    assert_eq!(SiiDte::find_or_fail(fresh.id).await?.sii_iecv_id, None);
    mark(&purchases, IecvStatus::Failed).await?;
    app.travel(1_i64.seconds());
    book.send_purchases(&[entry]).await?;

    Ok(())
}

#[laravel::test(app = certification)]
async fn a_failed_upload_leaves_the_book_failed(app: Application) -> laravel::Result<()> {
    let _ = app;
    let http = client::fake().with("*DTEUpload*", client::response().status(500));
    let entry = IecvPurchaseData::new(33, 1, "2020-09-10".parse()?, Rut::from_num(76_192_083));

    let result = IecvBook::new(company(), "2020-09")
        .send_purchases(&[entry])
        .await;

    assert!(result.is_err());
    assert_eq!(
        SiiIecv::query().first().await?.map(|book| book.status),
        Some(IecvStatus::Failed)
    );
    drop(http);

    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_book_that_cannot_be_written_is_refused(_app: Application) -> laravel::Result<()> {
    for period in ["2020", "2020-13", "20-09"] {
        let error = IecvBook::new(company(), period).sales_xml(&[]).await;
        assert!(error.is_err(), "{period}");
    }

    Ok(())
}

/// The answer of `QueryEstUp` with a book verdict.
fn verdict(send_state: &str, error: Option<&str>) -> FakeResponse {
    let details = error.map_or_else(String::new, |error| {
        format!("<ErrorEnvioLibro><DetErrEnvio>{error}</DetErrEnvio></ErrorEnvioLibro>")
    });
    let result = format!(
        "<RESULTADO_ENVIO><EstadoEnvio>{send_state}</EstadoEnvio>{details}</RESULTADO_ENVIO>"
    )
    .replace('<', "&lt;")
    .replace('>', "&gt;");

    client::response().body(format!(
        "<?xml version=\"1.0\"?><soapenv:Envelope \
         xmlns:soapenv=\"http://schemas.xmlsoap.org/soap/envelope/\"><soapenv:Body>\
         <getEstUpResponse><getEstUpReturn>{result}</getEstUpReturn></getEstUpResponse>\
         </soapenv:Body></soapenv:Envelope>"
    ))
}

async fn uploaded() -> laravel::Result<SiiIecv> {
    static NEXT: AtomicU32 = AtomicU32::new(1);

    // Track ids are unique, and so is the period of a book in flight.
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut book = SiiIecv::factory()
        .uploaded(number.to_string())
        .create()
        .await?;
    let period = format!("2019-{:02}", number % 12 + 1);
    update!(book { period }).await?;

    Ok(book)
}

async fn poll(book: &SiiIecv) -> laravel::Result<SiiIecv> {
    PollIecvTrackIdJob { book_id: book.id }
        .dispatch_sync()
        .await?;

    SiiIecv::find_or_fail(book.id).await
}

#[laravel::test(app = certification)]
async fn the_poll_applies_the_verdict(_app: Application) -> laravel::Result<()> {
    let events = event::fake();

    let http = client::fake().with("*QueryEstUp.jws", verdict("EPR", Some("document 3")));
    let book = poll(&uploaded().await?).await?;
    assert_eq!(book.status, IecvStatus::Accepted);
    assert!(book.accepted_at.is_some());
    assert_eq!(
        book.errors.map(|errors| errors.0),
        Some(json!(["document 3"]))
    );
    events.assert_dispatched_times::<IecvAccepted>(1);
    drop(http);

    let http = client::fake().with("*QueryEstUp.jws", verdict("RSC", Some("schema invalid")));
    let book = poll(&uploaded().await?).await?;
    assert_eq!(book.status, IecvStatus::Rejected);
    assert!(book.rejected_at.is_some());
    assert_eq!(
        book.errors.map(|errors| errors.0),
        Some(json!(["schema invalid"]))
    );
    events.assert_dispatched_times::<IecvRejected>(1);

    // A resolved book is left alone.
    assert_eq!(
        poll(&SiiIecv::find_or_fail(book.id).await?).await?.status,
        IecvStatus::Rejected
    );
    events.assert_dispatched_times::<IecvRejected>(1);
    drop(http);

    let http = client::fake().with("*QueryEstUp.jws", verdict("XXX", None));
    assert_eq!(poll(&uploaded().await?).await?.status, IecvStatus::Uploaded);
    drop(http);

    Ok(())
}

/// Certification with a queue that discards, so that a rescheduled poll does not run inline.
fn discarding_polls() -> Application {
    certification_builder()
        .with_envs([
            ("DATABASE_URL", common::database_url().as_str()),
            ("DB_MAX_CONNECTIONS", "1"),
            ("QUEUE_CONNECTION", "discard"),
        ])
        .create()
}

async fn assert_postponed() -> laravel::Result<()> {
    let _http = client::fake().with("*QueryEstUp.jws", verdict("PRD", None));
    let book = uploaded().await?;

    let polled = poll(&book).await?;

    assert_eq!(polled.status, IecvStatus::Uploaded);
    assert!(polled.poll_at > Some(laravel::now().timestamp() + 300_i64.seconds()));

    Ok(())
}

#[laravel::test(app = discarding_polls)]
async fn a_book_in_process_is_asked_about_again(_app: Application) -> laravel::Result<()> {
    assert_postponed().await
}

#[laravel::test(app = certification)]
async fn a_sync_queue_does_not_ask_again_at_once(_app: Application) -> laravel::Result<()> {
    assert_postponed().await
}

#[laravel::test(app = database)]
async fn the_poll_command_queues_each_due_book_once(app: Application) -> laravel::Result<()> {
    // MySQL rounds stored moments, and counts a write of the same values as no row changed, so
    // the clock stands on whole seconds and moves between writes.
    app.freeze_second();
    let queue = queue::fake();
    let older = uploaded().await?;
    let newer = uploaded().await?;
    SiiIecv::factory().create().await?;
    app.travel(1_i64.seconds());

    app.command("dte:poll-iecv-status")
        .await
        .assert_successful()
        .assert_error_output_contains("Dispatched 2 polling jobs for uploaded books.");

    queue.assert_pushed_times::<PollIecvTrackIdJob>(2);
    // The newest goes now, the next one after the backoff.
    assert!(
        SiiIecv::find_or_fail(older.id).await?.poll_at
            > SiiIecv::find_or_fail(newer.id).await?.poll_at
    );

    // As PHP, a book leased without delay is due again at once; the job itself writes only once.
    app.travel(1_i64.seconds());
    app.command("dte:poll-iecv-status")
        .await
        .assert_successful()
        .assert_error_output_contains("Dispatched 1 polling jobs");

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn the_send_command_files_the_month(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let _queue = queue::fake();

    app.command("dte:send-iecv")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("No issuer RUT could be resolved.");

    document("2020-08-31", 1).await?;
    app.command("dte:send-iecv --period 2020-07")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("No documents found to file for period [2020-07].");

    app.travel(1_i64.seconds());
    // The default period is last month, and an unknown type means sales.
    app.command("dte:send-iecv --type nonsense")
        .await
        .assert_successful()
        .assert_error_output_contains("(VENTA 2020-08) sent with Track ID: fake-iecv-track-id-");
    app.travel(1_i64.seconds());
    let mut bought = document("2020-08-30", 2).await?;
    update!(bought {
        document_type: DteType::PurchaseInvoice.code() as u8
    })
    .await?;
    app.command(
        "dte:send-iecv --type compra --period 2020-08 --issuer 11111111-1 --sender 12345678-5",
    )
    .await
    .assert_successful()
    .assert_error_output_contains("(COMPRA 2020-08) sent");

    let books = SiiIecv::query().order_by(SiiIecv::id.asc()).get().await?;
    assert_eq!(books.len(), 2);
    assert_eq!(
        books.iter().last().map(|book| book.sender.num),
        Some(12_345_678)
    );

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_purchase_book_leaves_own_sales_alone(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let _queue = queue::fake();
    let sale = document("2020-08-10", 1).await?;

    app.command("dte:send-iecv --type purchases --period 2020-08 --issuer 11111111-1")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("No documents found");

    let mut bought = document("2020-08-11", 2).await?;
    update!(bought {
        document_type: DteType::PurchaseInvoice.code() as u8
    })
    .await?;
    app.command("dte:send-iecv --type purchases --period 2020-08 --issuer 11111111-1")
        .await
        .assert_successful();

    let book = SiiIecv::query().first_or_fail().await?;
    assert!(book.xml.clone().unwrap_or_default().contains("77777777-7"));
    assert_eq!(
        SiiDte::find_or_fail(bought.id).await?.sii_iecv_id,
        Some(book.id)
    );
    assert_eq!(SiiDte::find_or_fail(sale.id).await?.sii_iecv_id, None);

    // The sales book neither takes the purchase invoice nor is blocked by it.
    mark(&book, IecvStatus::Accepted).await?;
    app.travel(1_i64.seconds());
    app.command("dte:send-iecv --type sales --period 2020-08 --issuer 11111111-1")
        .await
        .assert_successful();
    assert_eq!(
        SiiDte::find_or_fail(bought.id).await?.sii_iecv_id,
        Some(book.id)
    );

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn an_error_while_linking_marks_the_book_failed(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut bought = document("2020-09-11", 2).await?;
    update!(bought {
        document_type: DteType::PurchaseInvoice.code() as u8
    })
    .await?;
    laravel::db::table("sii_dtes")
        .update(laravel::db::values! { status: "unreadable" })
        .await?;
    let entry = IecvPurchaseData::new(46, 2, "2020-09-11".parse()?, company());

    let result = IecvBook::new(company(), "2020-09")
        .send_purchases(&[entry])
        .await;

    assert!(result.is_err());
    assert_eq!(
        SiiIecv::query().first().await?.map(|book| book.status),
        Some(IecvStatus::Failed)
    );

    Ok(())
}
