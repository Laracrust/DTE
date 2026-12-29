# DTE

[![Latest Version on crates.io](https://img.shields.io/crates/v/laracrust-dte.svg)](https://crates.io/crates/laracrust-dte)
[![Documentation](https://docs.rs/laracrust-dte/badge.svg)](https://docs.rs/laracrust-dte)
[![Latest stable test run](https://github.com/Laracrust/DTE/workflows/Tests/badge.svg)](https://github.com/Laracrust/DTE/actions)
[![Codecov coverage](https://codecov.io/gh/Laracrust/DTE/graph/badge.svg)](https://codecov.io/gh/Laracrust/DTE)

Comply with SII, the Chilean tax authority, within your Laravel Rust application.

```rust,no_run
use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::{Item, ReceiverData, Rut};

async fn invoice() -> laravel::Result<()> {
    let invoice = InvoiceBuilder::new()
        .received_by(
            ReceiverData::new(Rut::parse("76.543.210-3")?, "Helados S.A.")
                .activity("Retail")
                .address("Main 1")
                .commune("Santiago"),
        )
        .add_item(Item::new("Crema de Leche", 12_000))
        .build()
        .await?;

    println!("Invoice {} is queued for compilation.", invoice.id);

    Ok(())
}
```

> [!IMPORTANT]
>
> The XML follows the one of [Laragear DTE](https://github.com/Laragear/Dte), which passes the SII
> certification. SII certifies each issuer, not the library: complete the
> [certification process](CERTIFICATION.md) with your own company, certificate and CAF files, and
> make sure the values you put in each document are correct.

> [!WARNING]
>
> Folios, certificates and filed documents are legal records. A burned folio cannot be given
> back to SII through any API, a wrong invoice can only be corrected with a credit or debit note,
> and you must keep every XML for 6 years.

## Keep this package free

[![](.github/assets/support.png)](https://github.com/sponsors/DarkGhostHunter)

Your support allows me to keep this package free, up-to-date and maintainable. Alternatively, you can **spread the word on social media**.

## Requirements

* Rust 1.99 or later (edition 2024)
* Laravel Rust 0.7 (`laravel-rust`)
* The Laravel Rust scheduler and queue
* A cache store shared by every process (tokens and overlap locks)
* For PDF files, fonts installed on the machine

## Installation

```bash
cargo add laracrust-dte
cargo add async-trait # only to implement the contracts
```

### Cargo features

| Feature | Default | Enables |
|---|---|---|
| `sqlite` | Yes | `laravel-rust/database-sqlite` |
| `postgres` | No | `laravel-rust/database-postgres` |
| `mysql` | No | `laravel-rust/database-mysql` (MySQL and MariaDB) |
| `pdf` | No | PDF rendering with `fulgur`, without a browser. It adds about 380 crates |
| `imap` | No | The IMAP mailbox driver and the MIME parser |
| `ses` | No | The AWS SES (S3) mailbox driver and the MIME parser |

```bash
cargo add laracrust-dte --no-default-features --features postgres,pdf
```

## Set up

Register the provider. It adds the `DteConfig` section, the migrations, the `dte:*` commands, the views and the default resolvers.

```rust,no_run
use laracrust_dte::DteServiceProvider;
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(DteServiceProvider);
});
```

Then migrate your database as usual (`laravel migrate`). There is nothing to publish: views are overridden in `resources/views/vendor/dte/`, and your own XSD schemas go in `resources/xsd/`.

## What this library does to comply with SII

SII asks an application to receive CAF files that authorize folios, to stamp and sign each document, to pack documents in signed envelopes and check their status, to answer the documents received at its interchange mailbox, to print a legal PDF, to send the XML to the receiver, and to keep everything for 6 years. This crate stores CAF files, builds and signs the XML, packs, uploads and polls envelopes, reads the mailbox, answers documents, renders PDFs and keeps the XML apart from the data it was built from.

## Quickstart

### 1. Describe your company

Building a document without a company fails before any folio is used.

```rust,no_run
use laracrust_dte::{CompanyData, DteConfig, IssuerData, Rut};
use laravel::Application;

Application::configure().with_config(|config, _| {
    let issuer = IssuerData::new(Rut::from_num(76_123_456), "Helados S.A.")
        .activity("Food production")
        .activity_code("463020")
        .address("Main 1")
        .commune("Santiago")
        .resolution("2026-01-01", 0);

    config.section_mut::<DteConfig>().company =
        Some(CompanyData::new(issuer).sender_rut(Rut::from_num(12_345_678)));
});
```

For a company stored in the database, or for several companies, bind your own [resolvers](#multi-tenancy) instead.

### 2. Create a fake certificate and CAF

For development only; both commands refuse to run in production.

```bash
laravel dte:make-fake-cert
laravel dte:make-fake-caf --db            # invoices (33)
laravel dte:make-fake-caf --db --type=39  # receipts
```

Without `--db` or `--file`, `dte:make-fake-caf` only prints the XML. Use `--rut` on both commands when the company is not configured.

### 3. Schedule the background commands

```rust,no_run
use laravel::schedule::{self, Schedule};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("dte:check-cafs").every_two_hours().without_overlapping();
    schedule.command("dte:pack-ready").every_ten_minutes().without_overlapping();
    schedule.command("dte:poll-track-status").every_five_minutes().without_overlapping();
    schedule.command("dte:fetch-mailbox").hourly().without_overlapping();
    schedule.command("dte:reject-phantom-invoices").twice_daily(1, 13).without_overlapping();
    // Only if you file IECV books.
    schedule.command("dte:poll-iecv-status").hourly().without_overlapping();
}
```

> [!IMPORTANT]
>
> Keep `without_overlapping()` on every one of them, so two runs never process the same envelope, email or document. Its lock lives in your cache: use a shared store (`database`, `redis`), and `on_one_server()` with several servers.

## Documents (DTE)

| Builder | Type code | Description |
|---|---|---|
| `InvoiceBuilder` | 33 / 34 | Electronic invoice, or exempt invoice |
| `ReceiptBuilder` | 39 / 41 | Electronic receipt (boleta) |
| `CreditNoteBuilder` | 61 | Credit note |
| `DebitNoteBuilder` | 56 | Debit note |
| `DispatchGuideBuilder` | 52 | Dispatch guide |
| `InvoiceLiquidationBuilder` | 43 | Invoice liquidation (see [differences](#differences-from-the-php-package)) |
| `PurchaseInvoiceBuilder` | 46 | Purchase invoice |
| `AecCessionBuilder` | - | Cession of an invoice (AEC) |

Other SII document types are not built.

### Creating documents

Builder methods take and return the builder and never fail. `validate()` reports a wrong value, and `draft`, `build`, `build_sync`, `send` and `send_sync` call it before anything is written. The builder computes the totals and stores everything in one transaction.

```rust,no_run
use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::{ReceiverData, Rut};

async fn example() -> laravel::Result<()> {
    let receiver = ReceiverData::new(Rut::parse("76.123.456-0")?, "Ferreteria Perez Ltda.")
        .activity("Construction supplies")
        .email("compras@feperez.cl")
        .address("Avenida Principal 48")
        .commune("Osorno");

    let builder = InvoiceBuilder::new().received_by(receiver);
    # let _ = builder;

    Ok(())
}
```

Any model of yours can be a receiver by implementing `Receivable`, and an issuer with `Issuable`:

```rust,no_run
use laracrust_dte::{Receivable, ReceiverData, Rut};

struct Business {
    rut: Rut,
    name: String,
}

impl Receivable for Business {
    fn to_receiver(&self) -> ReceiverData {
        ReceiverData::new(self.rut.clone(), &self.name)
    }
}
```

### build, build_sync, draft, send

```text
draft()          build() / build_sync()              send() / send_sync()
mutable          compiled and signed XML             in an envelope of its own
Draft            Pending ... Outbox                  Packed, Sent, Accepted
```

* `draft()` stores the document and leaves it editable. It is never compiled on its own.
* `build()` stores it and queues the `CompileDte` job.
* `build_sync()` compiles it now, which takes a folio and signs the XML. A document with no folio available comes back as `RequiresCaf`.
* `send()` and `send_sync()` compile it and put it in its own envelope, queued or uploaded now. Sending documents one by one can get you throttled by SII: use them sparingly.

```rust,no_run
use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::models::SiiDte;

async fn example(id: i64) -> laravel::Result<()> {
    let draft = SiiDte::find_or_fail(id).await?;

    // Reload the draft into its builder, change it, and compile it.
    let invoice = InvoiceBuilder::hydrate(&draft).await?.build().await?;

    // Or send an already built document.
    invoice.send().await?;

    Ok(())
}
```

### Items

```rust,no_run
use laracrust_dte::builders::ReceiptBuilder;
use laracrust_dte::Item;

async fn example() -> laravel::Result<()> {
    let item = Item::new("Crema de Leche", 1_200)
        .quantity(10.0)
        .discount_percentage(15.0) // 15 %
        .tax(15, 1_900); // SII tax or retention code and its amount

    ReceiptBuilder::new()
        .add_item(item)
        .add_item(Item::new("Libro", 5_000).exempt(true))
        .build()
        .await?;

    Ok(())
}
```

Retention codes are subtracted from the total and additional taxes are added. An item of zero units is a tax-only line and loses its price. Receipts do not need a receiver; it is still wise on large amounts.

### Global discounts and surcharges

`target` says which amounts the modifier applies to: taxable (`Default`), `Exempt` or `NonBillable`. The description is cut at 45 characters.

```rust,no_run
use laracrust_dte::builders::ReceiptBuilder;
use laracrust_dte::{Item, ModifierTarget};

async fn example() -> laravel::Result<()> {
    ReceiptBuilder::new()
        .add_item(Item::new("Crema de Leche", 12_000))
        .global_discount(10, true, ModifierTarget::Default, "Spring discount")
        .build()
        .await?;

    Ok(())
}
```

### References

Purchase orders (801) and contracts (803) take your own document number, and may repeat. A reference to a previous DTE takes its official folio. The reason is limited to 90 characters and the folio to 18.

```rust,no_run
use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::{ReferenceData, ReferenceType};
use laravel::time::civil::date;

let builder = InvoiceBuilder::new().add_reference(
    ReferenceData::new(ReferenceType::PurchaseOrder, "100000513")
        .date(date(2026, 4, 1))
        .reason("Order for the display case"),
);
```

### Correcting a document

```rust,no_run
use laracrust_dte::builders::CreditNoteBuilder;
use laracrust_dte::models::SiiDte;
use laracrust_dte::{Item, ReceiverData, Rut};

async fn example(invoice: SiiDte) -> laravel::Result<()> {
    // Cancel it (a debit note cancels a credit note).
    invoice.annul(Some("Lost on the way")).await?;
    // Correct its text.
    invoice
        .amend(None, |note| note.add_item(Item::new("Kitchen supplies", 0)))
        .await?;
    // Take an amount off, or add one.
    invoice.discount(vec![Item::new("Flour", 990)], None).await?;
    invoice.surcharge(vec![Item::new("Flour 10KG", 9_990)], None).await?;

    // Or write the note yourself.
    CreditNoteBuilder::new()
        .received_by(ReceiverData::new(Rut::parse("76.482.465-2")?, "Cliente SpA"))
        .add_item(Item::new("Correction", 0))
        .amend(&invoice, "Legal name")
        .build()
        .await?;

    Ok(())
}
```

Only one credit note can annul a given invoice. If the customer must pay less, use a credit note; if more, a debit note.

### Dispatch guides and purchase invoices

`DispatchGuideBuilder` adds `transfer_motive`, `dispatch_type`, `with_vehicle`, `with_carrier`, `with_driver`, `to_destination` and `with_transport_schedule`. `InvoiceBuilder` adds `mark_as_tax_exempt` and `add_payment_term`. Every builder has `for_test_case` for [certification](CERTIFICATION.md).

### Creating documents by hand

The builders are a layer over the `SiiDte` model and its `SiiDtePayload` blocks (`header_id_doc`, `header_issuer`, `header_receiver`, `detail_items`, `references`, `global_modifiers`, `header_transport`), which hold the same data types as the builders. If you fill them yourself, use `save_draft` to recalculate the totals, create the `SiiDteReference` rows too, and compile with `laracrust_dte::compile(dte.id)` or `laravel dte:compile {id}`. You then own the consistency between the columns and the blocks, and the validation runs only at compile time.

### Cession (factoring)

`cede()` records the cession of an invoice. The crate does not upload it to SII: `laracrust_dte::aec::compile` writes and signs the AEC file, with the merchandise receipt XML you give it, and you submit it yourself.

```rust,no_run
use laracrust_dte::models::SiiDte;
use laracrust_dte::Rut;
use laravel::time::civil::date;

async fn example(invoice: SiiDte) -> laravel::Result<()> {
    let cession = invoice
        .cede()
        .to(Rut::parse("76.543.210-3")?, "Factoring Bank S.A.")
        .address("Av. El Golf 123, Las Condes", "cesiones@factoringbank.cl")
        .authorized_by(Rut::parse("12.345.678-5")?, "Juan Perez", "contact@mycompany.cl")
        .amount(invoice.amount_total) // the default; it may not exceed the total
        .due_date(date(2026, 12, 31))
        .build()
        .await?;

    Ok(())
}
```

### Consulting documents and status

`SiiDte` is a model. It has a condition per kind (`where_invoices`, `where_exempt_invoices`, `where_receipts`, `where_credit_notes`, `where_debit_notes`, `where_dispatch_guides`, `where_invoice_liquidations`, `where_purchase_invoices`) and per status (`where_pending`, `where_accepted`, `where_status(..)`). Statuses only move along the allowed transitions; terminal ones never change.

```rust,no_run
use laracrust_dte::models::SiiDte;
use laracrust_dte::DteStatus;

async fn example(id: i64) -> laravel::Result<()> {
    let accepted = SiiDte::query()
        .filter(SiiDte::where_invoices() & SiiDte::where_accepted())
        .first()
        .await?;

    if SiiDte::find_or_fail(id).await?.status == DteStatus::Accepted {
        println!("All good with SII.");
    }

    Ok(())
}
```

### Rejections, repairs and retries

* **Envelope rejection** (structure, signature, schema): the documents were not processed. They are detached and packed again, up to `envelopes.max_retries` times (default 3), keeping their folios.
* **Document rejection** (business data): the document becomes `Rejected` and `DteRejected` is dispatched. Its folio is spent: fix the data and clone it into a new draft, with a new folio, using `replicate_for_retry()`.
* **Accepted with repairs**: `is_accepted_with_repairs()`, the `repairs` column, the `has_repairs()` and `lacks_repairs()` conditions, and the raw answer in the payload's `sii_response`. Envelopes offer the same.
* **Retry the same document**: `retry::<Kind>()` returns its builder and `retry_using` applies your changes and builds it, keeping the folio.

```rust,no_run
use laracrust_dte::builders::InvoiceBuilder;
use laracrust_dte::models::SiiDte;
use laracrust_dte::Item;

async fn example(dte: SiiDte) -> laravel::Result<()> {
    dte.retry_using(|invoice: InvoiceBuilder| invoice.add_item(Item::new("Fixed data", 0)))
        .await?;

    let copy = dte.replicate_for_retry().await?;

    Ok(())
}
```

### Failures

When compiling, signing or uploading fails locally, the document returns to `Draft` with the stage and message in `failure` (`has_failure()`), and `DteFailed` is dispatched. The folio is released only when SII may have used it. Documents and envelopes stuck by a crashed worker are recovered by `dte:process-envelope {id} --reclaim-stale` after 30 minutes; until then a document that is building can't be compiled again. A `sending` envelope may or may not have reached SII, so reclaiming it can upload it twice.

## Envelopes and receipts

`dte:pack-ready` groups signed documents by sender and family into envelopes (`EnvioDTE` over SOAP, `EnvioBOLETA` over the REST API for receipts), queues their upload, and `dte:poll-track-status` follows them until SII answers, propagating the result to every document. Sizes, holding time and backoff are in `envelopes` in the config.

In the `local` and `testing` environments uploads return `fake-track-id-{id}` without contacting SII, and the SOAP services refuse to run.

The SOAP upload of a DTE envelope that times out, can't connect or gets a 5xx is posted again, up to 5 more times, so SII may receive the same file more than once. Receipt envelopes and IECV books are not retried that way. The crate does not detect a repeat: SII's boleta status list has `RPT` ("Envio Repetido Rechazado"), but how SII answers a repeated SOAP upload is not something this crate verifies, so check the SII website when a track id behaves oddly.

## Certificates

The default resolver reads one PKCS#12 file from `certificate.disk` and `certificate.path` (default `local`, `dte/certificate.p12`) with `certificate.password`. For several signers, bind a `CertificateResolver`:

```rust,no_run
use std::sync::Arc;

use async_trait::async_trait;
use laracrust_dte::{CertificateResolver, DigitalCertificate, Rut};
use laravel::container::Registrar;

struct FromDisk;

#[async_trait]
impl CertificateResolver for FromDisk {
    async fn certificate(&self, rut: Rut) -> laravel::Result<Option<DigitalCertificate>> {
        let bytes = std::fs::read(format!("certificates/{}.p12", rut.format_basic()))?;

        Ok(Some(DigitalCertificate::from_pkcs12(&bytes, "password")?))
    }
}

/// Call it from the `register` method of your own provider.
fn register(app: &mut Registrar) {
    app.singleton_as(async |_app| Ok(Arc::new(FromDisk) as Arc<dyn CertificateResolver>));
}
```

`DigitalCertificate` reads legacy and modern PKCS#12, and never prints the key or the password. Never commit `.p12` files or CAF keys: ignore the folder that holds them.

## CAF

SII only lets you download a CAF by hand from its website; there is no API.

```rust,no_run
use laracrust_dte::caf;

async fn example(xml: &str) -> laravel::Result<()> {
    let stored = caf::store(xml).await?; // or `caf::store_file(path)`

    Ok(())
}
```

The parser checks the folio range, the dates and that the private key matches the public one. It stores no expiry date, so `CafExpiring` only fires for rows that have one, such as fake CAFs. `dte:check-cafs` (`--threshold`, default 10 % of folios left) dispatches `CafNearDepleted` and `CafExpiring`. Allocation locks the CAF row, so concurrent requests never get the same folio, and `CafDepleted` is dispatched when there is none left.

### Annulling and restoring folios

```rust,no_run
use laracrust_dte::caf::{self, FolioRange};
use laracrust_dte::{DteType, Rut};

async fn example() -> laravel::Result<()> {
    let mut caf = caf::annul_folios(
        &Rut::from_num(76_123_456),
        DteType::Invoice,
        "Damaged folios",
        &[FolioRange::from(10), FolioRange::from((16, 18))],
    )
    .await?;

    caf.restore_folios(&[FolioRange::from(10)]).await?;

    Ok(())
}
```

Annulment is all or nothing, and refuses folios already handed out (`annul_used_folios` accepts them). It is **local only**: SII annuls folios through its website, and only for documents never sent. `dte.annul_folio("Damaged")` annuls the folio a document holds, and `dte.is_folio_annulled()` tells whether it is annulled.

## IECV books

Certification asks for a sales and a purchases book.

```rust,no_run
use laracrust_dte::iecv::{IecvBook, IecvPurchaseData};
use laracrust_dte::models::SiiDte;
use laracrust_dte::Rut;
use laravel::time::civil::date;

async fn example(sales: Vec<SiiDte>) -> laravel::Result<()> {
    let company = Rut::from_num(76_123_456);
    let mut purchase = IecvPurchaseData::new(33, 781, date(2026, 9, 1), Rut::from_num(99_888_777));
    purchase.amount_net = 30_082;
    purchase.iva_common_use = true;

    IecvBook::new(company.clone(), "2026-09").send_sales(&sales).await?;
    IecvBook::new(company, "2026-09")
        .common_iva_factor(0.60)
        .send_purchases(&[purchase])
        .await?;

    Ok(())
}
```

`sales_xml` and `purchases_xml` write and sign without storing or uploading. A period may be filed again while the book is local or `Failed`; once SII ruled, it is closed. The issuer's resolution and the sender resolver fill what you do not set. A purchases book links only your own purchase invoices (46); from the command line, they are the only documents it takes, and the sales book takes the rest. From the command line: `dte:send-iecv --period=2026-09 --type=sales --issuer=76123456-0`, then `dte:poll-iecv-status`.

To flag a purchase invoice you issue as common-use IVA, use `with_common_use_iva(true)`; the books emit `IVAUsoComun` for it. The proportional factor exists only in the purchases book.

## RCV (Registro de Compras y Ventas)

`sync_rcv` reconciles the CSV export of the SII portal, read line by line, in UTF-8 or ISO-8859-1.

```rust,no_run
use std::io::BufReader;

use laracrust_dte::{sync_rcv, RcvType};

async fn example() -> laravel::Result<()> {
    let file = BufReader::new(std::fs::File::open("rcv.csv")?);
    // Issuer and period are optional: the resolved issuer and the month of the oldest row.
    let report = sync_rcv(file, RcvType::Purchases, None, Some("2026-03")).await?;

    println!("{} matched, {} missing", report.matched, report.phantoms);

    Ok(())
}
```

It never treats absence as a rejection. It records purchases SII has and you don't as `PhantomPending` (types 33, 34 and 43), moves `Sent` sales with matching totals to `Accepted`, dispatches `DteAltered`, `DteUnregistered` and `DteOrphaned` for the differences, and only looks for orphans after the 10th of the following month. A wrong amount is corrected with a credit or debit note, never by editing the register.

## Interchange mailbox (DIM)

SII makes each business use one address to send and receive DTE XML.

### Reading

The `dte:fetch-mailbox` command (`--driver`, `--sender`) reads unread messages with the driver in `mailbox.default` and processes them: it validates signatures, asks SII about each document, stores the vendor documents and applies the responses to yours. A message is marked read once it was processed, and also when it can never be processed (no XML, malformed, refused or badly signed), which is logged; a failure of the database, SII or the network leaves it unread for the next run. The same message twice creates one record. SII is asked with `QueryEstDte`, as the receiver: a document it knows with the same date and total is stored as `Received`, and one it denies or does not have as `Forged`, which is never answered. Outside certification and production the SII check refuses to run, so no document is processed.

Drivers: `imap` (feature `imap`), `google`, `microsoft` (REST, no SDK; set `drivers.microsoft.mailbox`), and `aws_ses` (feature `ses`). POP3 is not supported. Add your own by binding the `MailboxDriver` contract, and replace the MIME parser with `MimeMessageParser`:

```rust,no_run
use std::sync::Arc;

use async_trait::async_trait;
use laracrust_dte::data::InboundEmailData;
use laracrust_dte::MailboxDriver;
use laravel::container::Registrar;

struct Tuta;

#[async_trait]
impl MailboxDriver for Tuta {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        Ok(Vec::new())
    }

    async fn mark_as_read(&self, _email: &InboundEmailData) -> laravel::Result<()> {
        Ok(())
    }
}

fn register(app: &mut Registrar) {
    app.singleton_as(async |_app| Ok(Arc::new(Tuta) as Arc<dyn MailboxDriver>));
}
```

Emails whose sender starts with a generic prefix (`info`, `ventas`, ...) or uses a personal domain (`gmail.com`, ...) are ignored; see `dim.disallowed_prefixes` and `dim.disallowed_domains`.

### Sending

Outgoing mail uses your Laravel mail configuration, or the mailer named by `DTE_DIM_MAILER`. When SII accepts an envelope, the XML is queued to each receiver (`DTE_AUTO_SEND_INTERCHANGE`). The receiver's address comes from the `ExchangeDirectory` contract: **SII publishes no service for it, and the default knows no address**, so bind one or nothing is mailed.

```rust,no_run
use std::sync::Arc;

use async_trait::async_trait;
use laracrust_dte::{ExchangeDirectory, Rut};
use laravel::container::Registrar;

struct Contacts;

#[async_trait]
impl ExchangeDirectory for Contacts {
    async fn exchange_email(&self, _rut: &Rut) -> laravel::Result<Option<String>> {
        Ok(Some("dte@receiver.cl".to_owned()))
    }
}

fn register(app: &mut Registrar) {
    app.singleton_as(async |_app| Ok(Arc::new(Contacts) as Arc<dyn ExchangeDirectory>));
}
```

A retried send may mail the same XML twice.

### Answering a document

Vendor documents are stored as `SiiInboundDocument`. After 8 days of reception at SII they are accepted by law ("aceptacion tacita").

```rust,no_run
use laracrust_dte::models::SiiInboundDocument;
use laracrust_dte::{DigitalCertificate, Rut};

async fn example(id: i64, certificate: DigitalCertificate) -> laravel::Result<()> {
    let mut document = SiiInboundDocument::find_or_fail(id).await?;

    // Accepting tells SII and returns the signed receipt (also mailed to the sender).
    let receipt_xml = document
        .accept(&Rut::from_num(76_123_456), "Santiago", &certificate, None)
        .await?;

    Ok(())
}
```

Or `reject()`, `reject_goods()`, `reject_partial()` and `confirm_goods_receipt()`. A document is answered once. `DTE_EXCHANGE_AUTO_EMAIL_RECEIPTS` turns the receipt mail off. `dte:reject-phantom-invoices` (`--days`, default 6) claims `PhantomPending` documents before the 8-day window closes.

**Never pay an invoice because it arrived by mail.** Wait until it shows in your RCV.

## PDF

With the `pdf` feature and fonts installed on the machine; without it `generate` fails, but `view` works.

```rust,no_run
use laracrust_dte::models::SiiDte;

async fn example(dte: SiiDte) -> laravel::Result<()> {
    let file = dte.pdf().generate().await?; // disk and path, under `dte/pdf/`
    let bytes = dte.pdf().binary().await?; // without storing
    let html = dte.pdf().view().await?.render()?; // print from the browser
    let url = dte.pdf().url().await?;
    let download = dte.pdf().download(Some("my_invoice.pdf")).await?;

    // Replace the file, store it elsewhere, print the transferable copy, then delete it.
    dte.pdf().disk("public").path("invoice.pdf").force(true).cedible(true).generate().await?;
    dte.pdf().disk("public").path("invoice.pdf").delete().await?;

    Ok(())
}
```

* A pending document is compiled first, taking a folio. Drafts are never compiled.
* An existing file is kept unless you `force(true)`.
* Also: `temporary_url`, `response()` to return the file from a handler, `view_with(name, data)`, `ted_columns` and `ted_error_correction_level`.
* The view is `dte::pdf.document` (MiniJinja). Override it in `resources/views/vendor/dte/pdf/document.html`, choose views per document type in `pdf.views`, or bind your own `PdfRenderer` for another engine.
* Do not use PDF files for thermal printers: send raw printer commands.

To generate on acceptance or compilation, listen to `DteCompiled` or `EnvelopeAccepted`.

## Validation

Data types check themselves against the SII limits:

```rust,no_run
use laracrust_dte::{ReceiverData, Rut};

let receiver = ReceiverData::new(Rut::from_num(76_123_456), "Helados S.A.");
let errors = receiver.validate();
```

The same limits are public in `laracrust_dte::validation::rules`. For uploads, use the `ValidCertificate` and `ValidCaf` rules:

```rust,no_run
use laracrust_dte::validation::{ValidCaf, ValidCertificate};
use laravel::http::UploadedFile;
use laravel::validation::Validate;

#[derive(Validate)]
struct Upload {
    #[validate(required, ValidCertificate::new().password_field("cert_pass"))]
    cert: Option<UploadedFile>,
    cert_pass: String,
    // `issuer` takes a field name or a RUT.
    #[validate(required, ValidCaf::new().issuer("76.123.456-0"))]
    caf: Option<UploadedFile>,
}
```

`ValidCertificate` needs a non-empty password and a certificate valid today. `ValidCaf` checks that the file is a signed CAF of the given RUT; a range already stored is refused by the database.

XSD validation of documents before signing is off by default (`DTE_XSD_VALIDATION`). Receipts and liquidations are not checked because SII's document schema does not list them.

## Multi-tenancy

By default the company comes from `DteConfig`. Bind your own resolvers to read it from the database: `IssuerResolver`, `SenderResolver` and `CertificateResolver`. Every background job passes the RUT it works for. For a single document, `issued_by(..)` sets the issuer.

```rust,no_run
use std::sync::Arc;

use async_trait::async_trait;
use laracrust_dte::{IssuerData, IssuerResolver, Rut};
use laravel::container::Registrar;

struct Settings;

#[async_trait]
impl IssuerResolver for Settings {
    async fn issuer(&self, rut: Option<Rut>) -> laravel::Result<Option<IssuerData>> {
        Ok(rut.map(|rut| IssuerData::new(rut, "Helados S.A.")))
    }
}

fn register(app: &mut Registrar) {
    app.singleton_as(async |_app| Ok(Arc::new(Settings) as Arc<dyn IssuerResolver>));
}
```

For received documents, bind `TenantResolver` to map the receiver RUT to your tenant; it travels with the `InboundDteReceived` and `InboundForgedDteReceived` events. All tenants share one mailbox: point their DIM at it.

## Commands

| Command | Description |
|---|---|
| `dte:make-fake-cert` | Fake PKCS#12 certificate (never in production) |
| `dte:make-fake-caf` | Fake CAF (never in production) |
| `dte:check-cafs` | Dispatch events for CAFs running out or expiring |
| `dte:compile {id}` | Compile a document |
| `dte:pack-ready` | Pack signed documents into envelopes and queue them |
| `dte:pack-manual {ids}...` | Pack the given documents (`--sync`) |
| `dte:process-envelope {id}` | Sign and upload an envelope |
| `dte:poll-track-status` | Ask SII about sent envelopes |
| `dte:fetch-mailbox` | Process unread interchange email |
| `dte:reject-phantom-invoices` | Claim phantom invoices before the deadline |
| `dte:send-iecv` | Build and upload an IECV book |
| `dte:poll-iecv-status` | Ask SII about uploaded books |
| `dte:purge` | Delete all DTE tables. Refused in testing and production |

## Events

| Event | When |
|---|---|
| `AecCessionCreating`, `AecCessionCreated` | Before and after a cession is stored |
| `CafLoaded`, `CafNearDepleted`, `CafDepleted`, `CafExpiring` | CAF life cycle |
| `CafFoliosAnnuled`, `CafFoliosRestored` | Folios annulled or restored |
| `DteCreating`, `DteCreated` | Before and after a document is stored |
| `DteCompiling`, `DteBuilding`, `DteBuilt`, `DteCompiled` | Compilation |
| `DteFailed`, `DteAccepted`, `DteRejected` | Outcome of a document |
| `EnvelopeSending`, `EnvelopeSent`, `EnvelopeAccepted`, `EnvelopeRejected` | Envelopes |
| `IecvSent`, `IecvAccepted`, `IecvRejected` | Books |
| `DteAltered`, `DteUnregistered`, `DteOrphaned` | RCV differences |
| `InboundDteReceived`, `InboundForgedDteReceived` | Documents arrived by mail |
| `InboundDteAnswered`, `InboundDteAcknowledged` | A received document was answered |

Listeners run after the surrounding transaction commits. `EnvelopeAccepted` and `DteAccepted` fire even when SII reported repairs: check for them in your listener.

## Authorization

The models are ordinary Laravel Rust models: protect them with policies of your own, as any other.

## Testing

In `testing` and `local` nothing reaches SII. `laracrust_dte::testing` gives a recording `DteFake` and fake company, certificate and CAF helpers, each of which only changes the application you pass.

```rust,no_run
use laracrust_dte::builders::ReceiptBuilder;
use laracrust_dte::testing::{self, DteFake};
use laracrust_dte::{DteType, Item};
use laravel::Application;

async fn example(app: Application) -> laravel::Result<()> {
    testing::fake_company(&app);
    let fake = DteFake::install(&app);

    ReceiptBuilder::new().add_item(Item::new("Bread", 1_190)).build().await?;

    fake.assert_created_for_times(DteType::Receipt, 1);
    assert_eq!(fake.last_created().map(|dte| dte.amount_total), Some(1_190));

    Ok(())
}
```

`DteFake` records the stored documents (it still writes to the test database) and keeps `build()` from compiling. `assert_created`, `assert_created_times`, `assert_created_for`, `assert_not_created`, `created`, `created_for` and `documents` are also there. To compile for real, add `testing::fake_certificates` and `testing::create_fake_caf`. To test SII answers, fake the HTTP client; to test your listeners, fake events.

## Configuration

Set values in `with_config` through `config.section_mut::<DteConfig>()`, or with environment variables:

| Variable | Setting | Default |
|---|---|---|
| `DTE_ENV` | `environment` | the application environment |
| `DTE_IVA_RATE` | `taxes.iva_rate` | 19 |
| `DTE_XSD_VALIDATION` | `validation.xsd_enabled` | false |
| `DTE_MAX_DOCUMENTS_DOCUMENTS` / `_RECEIPTS` | `envelopes.max` | 20 / 50 |
| `DTE_POLL_DELAY_SMALL` / `_LARGE` | `polling` | 0 |
| `DTE_CACHE_PREFIX` | `cache.prefix` | `dte` |
| `DTE_SOAP_TOKEN_TTL` | `soap.token_ttl` | 3600 |
| `DTE_QUEUE_DTE[_CONNECTION]`, `_ENVELOPE`, `_TRACK` | `queue` | `default` for documents |
| `DTE_CAF_DEPLETION_THRESHOLD` | `caf.depletion_threshold` | 10 |
| `DTE_PDF_DRIVER` | `pdf.driver` | `dompdf` (read, not used) |
| `DTE_DIM_MAILER` | `dim.mailer` | default mailer |
| `DTE_AUTO_SEND_INTERCHANGE` | `dim.auto_send_interchange` | true |
| `DTE_EXCHANGE_AUTO_EMAIL_RECEIPTS` | `dim.auto_email_receipts` | true |
| `DTE_EXCHANGE_CACHE_DIM` | `dim.addresses.cache` | true |
| `DTE_EXCHANGE_BATCH_SIZE` | `mailbox.batch_size` | 50 |
| `DTE_MAILBOX_DRIVER` | `mailbox.default` | `imap` |
| `DTE_IMAP_HOST`, `_PORT`, `_ENCRYPTION`, `_USERNAME`, `_PASSWORD` | `mailbox.drivers.imap` | |
| `MICROSOFT_GRAPH_CLIENT_ID`, `MICROSOFT_GRAPH_CLIENT_SECRET`, `MICROSOFT_GRAPH_TENANT_ID` | `mailbox.drivers.microsoft` | |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_REFRESH_TOKEN` | `mailbox.drivers.google` | |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_DEFAULT_REGION` | `mailbox.drivers.aws_ses` | |

`company`, `certificate` and the bucket of `aws_ses` are set in code. Set `certificate.password` from a secret; outside production an unset password means the fake certificate's `secret`.

## Differences from the PHP package

| PHP feature | Rust port | Reason |
|---|---|---|
| `Sii*` facades and process-wide resolvers | Builder types and container contracts | Laravel Rust has no facades, and no global state is shared |
| `ConfigurationManager::setCompany`, `resolve*Using` | `DteConfig.company` and resolver traits | Same |
| `build`, `draft` with a `$sync` flag | `build` and `build_sync`, `send` and `send_sync` | Named methods instead of flags |
| `vendor:publish` of config, migrations and schemas | Set in code; migrations come with the provider | Laravel Rust has no publishing |
| Exchange address looked up at SII over SOAP (`getEmailByCodigo`) | `ExchangeDirectory` contract; the default knows none, so automatic sending mails nothing | The service is not documented in SII's material |
| AEC sent to SII in envelopes | The AEC file is built and signed, not uploaded | The PHP package has no code for the upload either |
| `sii_certificate`, `sii_caf`, `sii_rut` rule strings | `ValidCertificate`, `ValidCaf`, and the `laracrust-rut` rules | Rules are types |
| `sii_certificate` checks the MIME type | Only opens the file | A file that opens is a PKCS#12 |
| `DteRules::RECEIVER` in `$request->validate` | `validate()` on the data, or `validation::rules` | Laravel Rust validates typed forms |
| `MailboxManager::extend` | Bind `MailboxDriver` | No manager pattern |
| `zbateson/mail-mime-parser` for SES | `mail-parser` behind `ses` / `imap` | Rust ecosystem |
| Dompdf by default, other drivers through `spatie/laravel-pdf` | `fulgur` behind `pdf`; other engines through `PdfRenderer` | No PHP libraries |
| `pdf()->customize(..)`, custom download headers | Override the view or bind `PdfRenderer`; only the file name of `download` | No renderer builder to expose |
| `pdf()->force(Closure)`, `->as(..)` | `force(bool)`, `path(..)` | Idiomatic Rust |
| jpg, gif and bmp stamp images | PNG only | The stamp is drawn as PNG |
| `Sii*::fake()` returning unsaved models, `withoutStoringDte` | `DteFake` records real stored documents | Faking the store keeps models and ids real |
| `InteractsWithSiiDte` trait | `testing::fake_company`, `fake_certificates`, `create_fake_caf` | No test base classes |
| Mocking the gateway classes | Fake the HTTP client | Gateways are concrete types |
| Laravel Octane | Not applicable | Long-running by design; no global state |
| Type 43 (liquidation) | Built as `<Documento>`, as PHP does, although SII's schema has `<Liquidacion>` | Kept until certification shows what SII takes |
| `CafManager::store` expiry date | Never set, as PHP | SII's CAF has no expiry field |
| Documents of a rejected IECV book | Can't be filed again, as PHP | Kept |
| PHP defects found while porting | Fixed where SII's documentation or schemas say otherwise | See below |

The XML differs from PHP's where PHP's is invalid for SII: element order in `IdDoc` and `Emisor`, the transport block, `MontoNF`, receipt envelopes, IECV additional taxes and purchase references, and `&` in the stamp. Also: a repeated mail never overwrites a stored document, a claim reserves the document first, a failed book is marked `Failed`, a purchases book never takes your sales, a boleta upload SII reports as `REC` is still processing, an accepted purchases period can't be filed twice, and SII receives `RFT` and `ERM` for goods claims.

MySQL returns the keys of a JSON column sorted, so there the additional taxes of a document are listed by code instead of in the order they were added, as PHP's would be.

## Laravel Boost

The crate ships guidelines and skills for AI agents in `resources/boost` (set up, documents, PDF, testing and certification).

## Security

* Folios are sequential numbers: they reveal business activity by law, so hiding ids is pointless.
* XML received from outside is parsed without DTDs, with bounded depth and size (including the attributes and namespaces of each element), and signatures are checked against the element that is read.
* **A signature does not say who signed.** It is checked with the certificate that travels inside the message, so anyone can make a key, sign, and pass: it proves the content was not altered, nothing more. Received documents are confirmed with SII, but a `RespuestaDTE` is not: whoever knows the folio and RUTs of a document you issued can mail an answer that stamps `accepted_at` or `rejected_at`. Treat those stamps as unverified notices, and confirm with SII before you act on them.
* Mail is only processed for the configured company, or for the RUTs your `TenantResolver` knows. With a resolver, return a tenant only for your own RUTs: for `None`, mail to any RUT but the configured company is refused.
* The `From` of an email is not verified. Receipts go to the address your `ExchangeDirectory` knows for the issuer, and only without one to the `From`.
* `dte:fetch-mailbox` also marks as read a message that can never be processed (no XML, malformed, refused or badly signed) and logs it. Only failures of the database, SII or the network leave a message unread for the next run.
* When a CAF file is uploaded by a user, validate it with `ValidCaf::new().issuer(..)`, naming the RUT of the company that uploads it. Without the issuer check, the file of another company is accepted.
* Keys, passwords and tokens stay out of `Debug` output, logs, errors and events.
* Terminal documents can't be changed.
* Never commit certificates or CAF keys.

If you discover a security issue, report a vulnerability in the repository instead of opening an issue.

## License

This package is not affiliated with SII, the Chilean government, or any company that implements SII connectors or ERP software.

Licensed under the [MIT license](LICENSE). [Laravel](https://laravel.com/) is a trademark of Taylor Otwell.
