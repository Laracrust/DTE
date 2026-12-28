//! The printable form of a document: view, file and responses.

mod common;
#[path = "common/documents.rs"]
mod documents;

use std::sync::Arc;

use async_trait::async_trait;
use laracrust_dte::builders::{DispatchGuideBuilder, InvoiceBuilder};
use laracrust_dte::models::SiiDte;
use laracrust_dte::{
    CompanyData, DteConfig, DteError, DteStatus, Item, PdfRenderer, ReceiverData, Rut,
};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::prelude::*;
use laravel::storage;
use laravel::time::{Timestamp, ToSpan};

/// Answers with a marker instead of a PDF, so that the file behaviour needs no `pdf` feature.
struct Stub;

#[async_trait]
impl PdfRenderer for Stub {
    async fn render(&self, html: &str) -> laravel::Result<Vec<u8>> {
        Ok(format!("stub:{}", html.len()).into_bytes())
    }
}

struct StubProvider;

impl ServiceProvider for StubProvider {
    fn register(&self, app: &mut Registrar) {
        app.singleton_as(async |_app| Ok(Arc::new(Stub) as Arc<dyn PdfRenderer>));
    }
}

/// The golden application with the stub renderer.
fn stubbed() -> Application {
    common::configure()
        .with_providers(|providers| {
            providers.add(StubProvider);
        })
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(CompanyData::new(documents::golden_issuer()));
        })
        .refresh_database()
        .create()
}

fn receiver() -> ReceiverData {
    ReceiverData::new(Rut::from_num(77_777_777), "Cliente Uno")
        .activity("Alimentos")
        .address("Calle Dos 2")
        .commune("La Florida")
        .city("Santiago")
}

fn builder() -> InvoiceBuilder {
    InvoiceBuilder::new()
        .received_by(receiver())
        .add_item(Item::new("Pan amasado", 1_000).quantity(3).code("P-1"))
        .add_item(Item::new("Licencia", 250_000).discount_percentage(10))
        .add_item(Item::new("Asesoria", 5_000).exempt(true))
}

async fn invoice(app: &Application) -> laravel::Result<SiiDte> {
    documents::prepare(app).await?;
    builder().build_sync().await
}

async fn html(dte: &SiiDte, cedible: bool) -> laravel::Result<String> {
    Ok(dte
        .pdf()
        .cedible(cedible)
        .view()
        .await?
        .render()?
        .into_string())
}

#[laravel::test(app = stubbed)]
async fn the_view_prints_every_legal_field(app: Application) -> laravel::Result<()> {
    let dte = invoice(&app).await?;
    let plain = html(&dte, false).await?;

    for field in [
        "EJEMPLO S.A.",
        "Insumos de Computacion",
        "Teatinos 120, Piso 4",
        "11.111.111-1",
        "FACTURA ELECTR\u{d3}NICA",
        "N\u{b0} 1",
        "S.I.I. - SANTIAGO",
        "Cliente Uno",
        "77.777.777-7",
        "Alimentos",
        "Calle Dos 2",
        "La Florida, Santiago",
        "27/09/2020",
        "P-1",
        "Pan amasado",
        "$3.000",
        "10%",
        "$225.000",
        "(Exento)",
        "Monto Exento",
        "Monto Neto",
        "IVA (19%)",
        "TOTAL",
        "Timbre Electr\u{f3}nico SII",
        "Res. 0 de 2020",
        "data:image",
    ] {
        assert!(plain.contains(field), "missing {field}");
    }
    assert!(!plain.contains("CEDIBLE"));
    assert!(!plain.contains("Ley 19.983"));

    let cedible = html(&dte, true).await?;

    assert!(cedible.contains("CEDIBLE"));
    assert!(cedible.contains("Ley 19.983"));

    Ok(())
}

#[laravel::test(app = stubbed)]
async fn a_dispatch_guide_prints_its_transport(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let dte = DispatchGuideBuilder::new()
        .received_by(receiver())
        .add_item(Item::new("Caja", 100))
        .transfer_motive(5)
        .dispatch_type(2)
        .with_vehicle("ABCD12", None)
        .with_driver(Rut::from_num(12_345_678), "Juan Soto")
        .to_destination("Camino 1000", "Maipu", None)
        .build_sync()
        .await?;
    let page = html(&dte, true).await?;

    for field in [
        "GU\u{cd}A DE DESPACHO ELECTR\u{d3}NICA",
        "Traslados internos",
        "a instalaciones del cliente",
        "ABCD12",
        "12.345.678-5",
        "Juan Soto",
        "Camino 1000",
        "Maipu",
        "CEDIBLE CON SU FACTURA",
    ] {
        assert!(page.contains(field), "missing {field}");
    }

    Ok(())
}

#[laravel::test(app = stubbed)]
async fn an_application_replaces_the_view_and_adds_variables(
    app: Application,
) -> laravel::Result<()> {
    let dte = invoice(&app).await?;
    let view = dte
        .pdf()
        .view_with("dte::pdf.document", data! { sii_office => "Arica" })
        .await?;

    assert!(view.render()?.into_string().contains("S.I.I. - Arica"));

    let refused = dte.pdf().view_with("dte::pdf.document", 1).await;

    assert!(refused.is_err());
    assert!(dte.pdf().ted_columns(31).view().await.is_err());

    Ok(())
}

#[laravel::test(app = stubbed)]
async fn the_file_is_stored_once_unless_forced_and_can_be_removed(
    app: Application,
) -> laravel::Result<()> {
    storage::fake("public")?;
    let dte = invoice(&app).await?;
    let data = dte.pdf().generate().await?;
    let disk = storage::disk("local")?;

    assert_eq!(data.disk, "local");
    assert!(
        data.path.starts_with("dte/pdf/11111111-1_33_1_"),
        "{}",
        data.path
    );
    assert!(data.path.ends_with(".pdf"));

    disk.put(&data.path, "existing").await?;
    dte.pdf().generate().await?;
    assert_eq!(&disk.get(&data.path).await?[..], b"existing");

    dte.pdf()
        .force(true)
        .ted_columns(10)
        .ted_error_correction_level(3)
        .generate()
        .await?;
    assert!(disk.get(&data.path).await?.starts_with(b"stub:"));

    assert!(!dte.pdf().disk("public").url().await?.is_empty());
    let expires = Timestamp::now() + 5.minutes();
    assert!(!dte.pdf().temporary_url(expires).await?.is_empty());

    dte.pdf().delete().await?;
    assert!(!disk.exists(&data.path).await?);
    dte.pdf().delete().await?;

    let named = dte.pdf().path("custom/name.pdf").generate().await?;
    assert_eq!(named.path, "custom/name.pdf");
    assert!(disk.exists("custom/name.pdf").await?);

    let archived = dte.pdf().disk("public").generate().await?;
    assert!(storage::disk("public")?.exists(&archived.path).await?);

    Ok(())
}

#[laravel::test(app = stubbed)]
async fn responses_show_or_save_the_document(app: Application) -> laravel::Result<()> {
    let dte = invoice(&app).await?;
    let shown = dte.pdf().response().await?.into_http();
    let saved = dte.pdf().download(Some("a\"b.pdf")).await?.into_http();

    assert_eq!(shown.headers()["content-type"], "application/pdf");
    assert!(
        shown.headers()["content-disposition"]
            .to_str()?
            .starts_with("inline; filename=\"11111111-1_33_1_")
    );
    assert_eq!(
        saved.headers()["content-disposition"],
        "attachment; filename=\"a_b.pdf\""
    );

    Ok(())
}

#[laravel::test(app = stubbed)]
async fn a_pending_document_is_compiled_and_a_draft_is_refused(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let draft = builder().draft().await?;
    let error = draft.pdf().generate().await.unwrap_err();

    assert!(matches!(
        error.downcast_ref::<DteError>(),
        Some(DteError::InvalidInput(_))
    ));

    let queue = laravel::queue::fake();
    let pending = builder().build().await?;
    let data = pending.pdf().generate().await?;
    let stored = SiiDte::find_or_fail(pending.id).await?;

    assert_eq!(stored.status, DteStatus::Outbox);
    assert!(data.path.contains("_33_1_"), "{}", data.path);
    drop(queue);

    Ok(())
}

#[cfg(not(feature = "pdf"))]
#[laravel::test(app = documents::app)]
async fn without_the_feature_generate_fails_and_the_view_works(
    app: Application,
) -> laravel::Result<()> {
    let dte = invoice(&app).await?;
    let error = dte.pdf().generate().await.unwrap_err();

    assert_eq!(
        error.downcast_ref::<DteError>(),
        Some(&DteError::PdfUnavailable)
    );
    assert!(html(&dte, false).await?.contains("Cliente Uno"));

    Ok(())
}

/// Counts the `/Type /Page` dictionaries, not the `/Pages` tree, and checks they are Letter.
#[cfg(feature = "pdf")]
fn assert_one_letter_page_with_stamp(pdf: &[u8]) {
    let text = String::from_utf8_lossy(pdf);
    let pages = text
        .match_indices("/Type /Page")
        .filter(|(at, found)| !text[at + found.len()..].starts_with('s'))
        .count();

    assert!(pdf.starts_with(b"%PDF"));
    assert_eq!(pages, 1);
    assert!(text.contains("/MediaBox [0 0 612 792]"), "not Letter");
    assert!(text.contains("/Subtype /Image"), "no stamp image");
}

#[cfg(feature = "pdf")]
#[laravel::test(app = documents::app)]
async fn an_invoice_is_one_letter_page_with_the_stamp(app: Application) -> laravel::Result<()> {
    let dte = invoice(&app).await?;

    for cedible in [false, true] {
        let pdf = dte.pdf().cedible(cedible).binary().await?;

        if let Ok(directory) = std::env::var("PDF_OUT") {
            std::fs::write(format!("{directory}/invoice-{cedible}.pdf"), &pdf)?;
        }
        assert_one_letter_page_with_stamp(&pdf);
    }

    Ok(())
}
