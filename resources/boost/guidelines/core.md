# Chilean tax documents (DTE)

- Use `laracrust_dte` to issue and receive SII documents. Register `DteServiceProvider` in `with_providers`; it adds the `DteConfig` section, the migrations, the `dte:*` commands and the `dte::` views.
- Build documents with `builders::{InvoiceBuilder, ReceiptBuilder, CreditNoteBuilder, DebitNoteBuilder, DispatchGuideBuilder, PurchaseInvoiceBuilder, InvoiceLiquidationBuilder}`. Setters never fail; `draft`, `build`, `build_sync`, `send` and `send_sync` validate before writing and before a folio is used. There are no facades.
- Company, sender and certificate come from `DteConfig` or the `IssuerResolver`, `SenderResolver` and `CertificateResolver` contracts, bound with `singleton_as`.
- Schedule `dte:check-cafs`, `dte:pack-ready`, `dte:poll-track-status`, `dte:fetch-mailbox` and `dte:reject-phantom-invoices` with `without_overlapping()`.
- Never edit or delete an issued document's row to fix it: issue a credit note (`annul`, `amend`, `discount`) or debit note (`surcharge`). Keep XML for 6 years.
- Never commit `.p12` files or CAF XML, and never log them.
- Never call SII hosts from tests; in `testing` and `local` uploads are faked. SII certifies each issuer, not the crate: say so if the developer assumes their company is already certified.
- Activate the `laracrust-dte-setup`, `laracrust-dte-build`, `laracrust-dte-pdf`, `laracrust-dte-testing` or `laracrust-dte-certification` skill for those tasks.
