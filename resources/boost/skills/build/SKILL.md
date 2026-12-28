---
name: laracrust-dte-build
description: "Use this skill when creating, correcting, retrying, ceding or querying Chilean tax documents (invoices, receipts, credit and debit notes, dispatch guides) with laracrust-dte."
---

## Build

```rust
let dte = InvoiceBuilder::new()
    .received_by(ReceiverData::new(rut, "Helados S.A.").activity("..").address("..").commune(".."))
    .add_item(Item::new("Crema", 12_000).quantity(2.0))
    .build()
    .await?;
```

- `draft()` keeps it editable (`InvoiceBuilder::hydrate(&dte)` reloads it); `build()` queues compilation; `build_sync()` compiles now and takes a folio; `send()`/`send_sync()` also envelope it (use sparingly).
- Receipts need no receiver. Items: `quantity`, `discount_percentage(15.0)`, `discount_amount`, `exempt(true)`, `tax(code, amount)`. Totals are computed for you.
- `global_discount(value, is_percent, ModifierTarget::Default, "text")` and `global_surcharge`.
- `add_reference(ReferenceData::new(ReferenceType::PurchaseOrder, "PO-1").date(d).reason(".."))`.
- Money is whole pesos (`i64`).

## Correct and retry

`dte.annul(reason)`, `dte.amend(reason, |note| ..)`, `dte.discount(items, reason)`, `dte.surcharge(items, reason)`. A rejected document spent its folio: `replicate_for_retry()`. A failed one is a draft again: `retry_using(|builder: InvoiceBuilder| ..)`.

## Cede and query

`dte.cede().to(..).address(..).authorized_by(..).build()` records a cession; `aec::compile` writes the file, which the crate does not upload. Query with `SiiDte::where_invoices() & SiiDte::where_accepted()`.
