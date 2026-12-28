# Certification & Production

> [!CAUTION]
>
> Certification and production need a **real digital certificate**, [bought separately](https://www.sii.cl/servicios_online/1039-certificado_digital-1182.html). **This crate has not been certified with SII yet**: you are the first to run it against SII's servers. Keep the XML you send and check what SII answers.

Certification has no API of its own: you build documents, envelopes, books and PDFs as in production, with the environment pointing at SII's test servers. Each phase must pass on the SII website before the next one:

1. **Set de Pruebas.** Create the documents SII assigns you, send them and upload your sales and purchases books.
2. **Simulacion.** Send a batch of realistic documents.
3. **Intercambio de Informacion.** Receive and accept the supplier invoices SII sends you.
4. **Documentos Impresos.** Generate the PDF of your documents.

Then you sign the compliance declaration on the SII portal and receive the resolution that authorizes production.

## Before you start

1. **Certificate.** Put the PKCS#12 file on `certificate.disk` at `certificate.path` with `certificate.password`, or bind a `CertificateResolver` (see the [README](README.md#certificates)).
2. **Company.** Register the issuer with your **certification** resolution date and number, published on the SII certification portal, and the RUT that sends (`RutEnvia`), which often differs from the issuer:

```rust
use laracrust_dte::{CompanyData, DteConfig, IssuerData, Rut};
use laravel::Application;

Application::configure().with_config(|config, _| {
    let issuer = IssuerData::new(Rut::from_num(76_123_456), "Tu empresa SpA")
        .activity("Software")
        .activity_code("620100")
        .address("Calle Falsa 123")
        .commune("Santiago")
        .resolution("2026-01-01", 0);

    config.section_mut::<DteConfig>().company =
        Some(CompanyData::new(issuer).sender_rut(Rut::from_num(12_345_678)));
});
```

3. **Environment.** Set `DTE_ENV=certification`.
4. **Clean tables and CAFs.** `laravel dte:purge`, then authorize folios on the certification portal, download a CAF for each document type and load it with `caf::store_file`.

## Servers

Nothing to configure by hand: `DTE_ENV` selects them.

| What | `certification` | `production` |
|---|---|---|
| Documents and books (SOAP) | `maullin.sii.cl` | `palena.sii.cl` |
| Receipts API | `apicert.sii.cl` (upload `pangal.sii.cl`) | `api.sii.cl` (upload `rahue.sii.cl`) |
| Claims on supplier invoices | `ws2.sii.cl` | `ws1.sii.cl` |

## Phase 1: Set de Pruebas

SII hands you a list of document specifications. Build each one with its builder; `for_test_case` adds the `SET` reference line that must come first, and it survives `annul`, `amend` and `modify`. Use a different real receiver RUT on each invoice.

```rust,no_run
use laracrust_dte::builders::{CreditNoteBuilder, InvoiceBuilder};
use laracrust_dte::models::SiiDte;
use laracrust_dte::{Item, ReceiverData, Rut};

async fn example(receiver: ReceiverData, original: SiiDte) -> laravel::Result<()> {
    InvoiceBuilder::new()
        .received_by(receiver.clone())
        .add_item(Item::new("Cajon AFECTO", 1_599).quantity(135.0))
        .for_test_case("5034081-1")
        .build()
        .await?;

    CreditNoteBuilder::new()
        .received_by(receiver)
        .add_item(Item::new("Correction", 0))
        .for_test_case("5034081-5")
        .amend(&original, "Corrige giro del receptor")
        .build()
        .await?;

    Ok(())
}
```

`dte:pack-ready` sends them (or `dte.send()` for one by one), and `dte:poll-track-status` reports SII's answer. Run a queue worker.

### Sales book

File the documents SII received, all of one month:

```rust,no_run
use laracrust_dte::iecv::IecvBook;
use laracrust_dte::models::SiiDte;
use laracrust_dte::Rut;

async fn example(sent: Vec<SiiDte>) -> laravel::Result<()> {
    IecvBook::new(Rut::from_num(76_123_456), "2026-09")
        .send_sales(&sent)
        .await?;

    Ok(())
}
```

Or run `laravel dte:send-iecv --period=2026-09 --type=sales`.

### Purchases book

These are supplier documents, so you describe each one from the data of the test set. Taxes are computed from the net amount.

```rust,no_run
use laracrust_dte::iecv::{IecvBook, IecvPurchaseData};
use laracrust_dte::Rut;
use laravel::time::civil::date;

async fn example() -> laravel::Result<()> {
    let supplier = Rut::from_num(99_888_777);
    let mut physical = IecvPurchaseData::new(30, 234, date(2026, 9, 1), supplier.clone());
    physical.amount_net = 45_899;
    let mut common_use = IecvPurchaseData::new(33, 781, date(2026, 9, 1), supplier.clone());
    common_use.amount_net = 30_082;
    common_use.iva_common_use = true;
    let mut note = IecvPurchaseData::new(61, 451, date(2026, 9, 1), supplier);
    note.amount_net = 2_880;
    note.reference_type = Some(30);
    note.reference_folio = Some(234);

    IecvBook::new(Rut::from_num(76_123_456), "2026-09")
        .common_iva_factor(0.60) // the factor SII gives
        .send_purchases(&[physical, common_use, note])
        .await?;

    Ok(())
}
```

Other fields: `amount_exempt`, `no_cost` (`IndSinCosto`) and `iva_retained_total` (`IVARetTotal`). Then run `dte:poll-iecv-status`.

## Phase 2: Simulacion

Create a realistic week of documents, with references, annulments, discounts and surcharges, through the builders, and send them as in production.

## Phase 3: Intercambio

1. Process SII's mail. Set `DTE_MAILBOX_DRIVER` and run `laravel dte:fetch-mailbox --sender=sii_dte_intercambio@sii.cl`, or call `laracrust_dte::process_inbound` with an `InboundEmailData` holding a downloaded XML file.
2. Accept each document: `SiiInboundDocument::accept(signer, location, certificate, None)` tells SII and returns the signed receipt, which is mailed to the sender.

## Phase 4: Documentos impresos

With the `pdf` feature and fonts installed, `dte.pdf().generate()` writes each PDF with its stamp; `cedible(true)` prints the transferable copy. If SII wants one file, merge them with any PDF tool.

## Phases 5 and 6: Declaration and authorization

Sign the declaration on the SII portal. **Once you sign, you lose access to SII's free web application**: back up your historical data first.

When SII authorizes you, set `DTE_ENV=production`, register the production resolution, and remove the certification leftovers **before** you switch: `dte:purge` is refused in `production`.
