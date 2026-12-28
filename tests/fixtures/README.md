# Test fixtures

`golden/` is what the PHP package `laragear/dte` (commit 9b5f689) produces. **Never edit a golden by hand, and never change one to make a test pass.**
Everything here is fake: keys, certificates, CAFs, RUTs and companies. The fake certificate and CAF keys come from the PHP package's `tests/stubs`.

## Regenerate

From the crate directory, with a PHP 8.5 that can run the PHP package's tests (the package is only read):

```bash
php .agents/golden/generate.php [/path/to/laragear/Dte]
```

On the development machine `php` is `flatpak-spawn --host /var/home/italo/.local/share/lerd/bin/php`. The script rewrites `golden/`, `caf/` and the copied stubs; two runs give identical files.
It boots Orchestra Testbench on a temporary copy of its skeleton, with a fresh in-memory SQLite database for every case. No request is made to SII.

## Fixed inputs

| What | Value |
| --- | --- |
| Clock | `2020-09-27T18:37:31`, `America/Santiago` (`TmstFirma`, `TSTED`, envelope, AEC, books, receipt) |
| Certificate | `static/user_password_is_password.pfx`, password `password` |
| Issuer and sender | RUT `11111111-1`, `EJEMPLO S.A.`, resolution `2020-07-31` number `0` |
| CAFs 33, 39, 56, 61 | `static/autorizacion{type}.xml`, folios from 1 |
| CAFs 34, 43, 46, 52 | `caf/caf{type}.xml`, folios 1 to 100 |

`caf/caf{type}.xml` is the output of PHP `dte:make-fake-caf` (kept untouched in `golden/caf/fake_{type}/document.xml`, key pinned to `static/caf33.key`) with one change:
the placeholder `FRMA` text `dummy-signature` is replaced by its Base64, because PHP's `CafParser` rejects the untouched file.

Each case starts from an empty database, so its folio is 1 unless it compiles other documents first.

## Encoding

`document.xml` files are the bytes PHP stores: ISO-8859-1 (characters outside it are numeric references), except `seed/` (UTF-8 declaration); `c14n` outputs are UTF-8. Do not re-save them; `.gitattributes` disables line-ending conversion.

## Layout

- `golden/documents/<case>/`: `input.json`, `blocks.json` (the stored `sii_dte_payloads` block columns), `totals.json` (folio and ledger columns), `document.xml` (compiled, stamped, signed).
- `golden/envelopes/<case>/`: `input.json` (header values; documents in sort order with their folios), `document.xml`.
- `golden/aec/<case>/`, `golden/iecv/<case>/`, `golden/receipt/<case>/`, `golden/seed/<case>/`, `golden/caf/<case>/`: `input.json`, `document.xml`.
- `golden/c14n/<case>/`: `input.xml`, `input.json` (`element`: local name of the first matching node canonicalized in context with `C14N(false, false)`; absent: the whole document through PHP `XmlCanonicalizer`), `output.c14n`.
- `golden/pdf417/<data>/c{columns}_s{level}/`: `input.json`, `data.bin` (exact bytes encoded), `codewords.json` (`code_words` including length, padding and error correction; `row_patterns` are the bit patterns per row), `bitmap.txt` (the rendered PNG, one line per pixel row, `1` is black; scale 3, ratio 3, padding 20).

### `documents/*/input.json`

Builder calls, applied in this order: `builder` (which builder), `issuer`, `receiver` (null or absent: none), `issued_on` (Santiago time), `exempt` (`asExempt(amount)`), `items` (`addItem`, keys as PHP `Item::toArray`), `global_modifiers`, `test_case` (`forTestCase`), `correction` (`annul`, `amend`, `discount`, `charge`), `references` (`addReference`), `payment_term`, `transport`, `common_use_iva`, `net_amount_indicator`, `non_billable`.
`after`: cases compiled first in the same database (they set the folio and, for `credit_note_annul_existing`, are the referenced document). `rebuild`: the builder is saved with `draft()`, hydrated into a new builder, given `add_items`, then built.

The `ground_truth_dte_case_*` outputs equal the PHP stubs of the same name. PHP made those with cached facade builders, so case `n` also carries the items and global modifiers of the earlier cases of its kind; `input.json` lists the effective ones.

## Coverage of the required cases

All paths are below `golden/`.

| Item | Cases |
| --- | --- |
| Every document kind | 33 `documents/invoice_basic`; 34 `invoice_exempt`, `invoice_exempt_override`; 39 `receipt_basic`, `receipt_anonymous`; 43 `invoice_liquidation`; 46 `purchase_invoice`; 52 `dispatch_guide_basic`; 56 `debit_note_charge`; 61 `credit_note_annul` |
| Exempt, mixed, zero-quantity items | `documents/invoice_exempt`, `invoice_mixed`, `zero_quantity_debit_note`, `zero_quantity_credit_note`, `invoice_item_all_fields`, `item_rounding` |
| Percent and amount global modifiers on each target | `documents/global_{discount,surcharge}_{percent,amount}_{affected,exempt,non_billable}`, `global_modifiers_combined` |
| Item discounts | `documents/item_discount_percent`, `item_discount_amount` |
| Additional taxes and retentions | `documents/additional_tax`, `additional_tax_multiple`, `retention_purchase_invoice`, `retention_and_tax` |
| References | `documents/references`, `reference_test_case`, `credit_note_test_case`, `credit_note_annul_existing` |
| Credit note annul, amend, discount | `documents/credit_note_annul`, `credit_note_amend`, `credit_note_discount` |
| Transport | `documents/dispatch_guide_transport`, `dispatch_guide_type_{1,2,3}` |
| Non-export dispatch reasons | `documents/dispatch_guide_motive_{1..7}` |
| Payment terms | `documents/payment_term` |
| Accents, `&`, `<`, quotes, outside ISO-8859-1 | `documents/chars_accents`, `chars_xml`, `chars_outside_latin1`, `chars_long_names` |
| Hydrate and rebuild | `documents/rebuild_invoice`, `rebuild_dispatch_guide` |
| Header flags | `documents/net_amount_indicator`, `non_billable`, `common_use_iva` |
| DTE and boleta envelopes | `envelopes/ground_truth_set`, `dte_mixed`, `boleta` |
| AEC | `aec/ground_truth_case_1`, `with_debtor_email` |
| IECV sales and purchases with common-use IVA | `iecv/sales`, `sales_common_use`, `purchases`, `purchases_common_use`, `purchases_common_use_no_factor` |
| Signed seed, SOAP and REST | `seed/soap`, `seed/rest` |
| Commercial receipt | `receipt/commercial` |
| RespuestaDTE | none: the PHP package has no `RespuestaDTE` builder (its `RespuestaDteMail` attaches the commercial receipt) |
| C14N samples | `c14n/*` |
| PDF417 code words and bitmap, four TEDs | `pdf417/ted_invoice`, `ted_receipt`, `ted_accents_utf8`, `ted_accents_latin1` (each at 4 settings); short data: `short_multiple_of_6`, `short_incomplete` |
| Fake CAF | `caf/fake_{34,43,46,52}` |

No PHP builder produces types 30, 32 or 41, so they have no case.

## Where PHP output is rejected by its own schemas

These goldens are faithful PHP output and are **not** schema-valid. `.agents/golden/xsd-report.php` lists them.

- `documents/dispatch_guide_type_*`, `dispatch_guide_transport`, `rebuild_dispatch_guide`: `TipoDespacho` is out of order.
- `documents/non_billable`: `MontoNoFacturable` instead of `MontoNF`.
- `documents/invoice_liquidation`: type 43 is not in the `TipoDTE` enumeration of `DTE_v10.xsd`; the receipts (39) are not either.
- `envelopes/boleta`: does not pass `EnvioBOLETA_v11.xsd` (boletas use invoice element names, `IndServicio` is missing).

## Other files

`ground_truth_*.xml`, `zero_quantity_dte.xml`, `static/`, `SiiAuthResponse*.xml`, `stub_ted.xml`, the other XML stubs and `*.xsd` are byte copies of the PHP `tests/stubs`. `TED` for `pdf417` is PHP `TedExtractor` output, which is UTF-8 bytes (`ted_accents_latin1` feeds ISO-8859-1 instead).
`ted_accents_latin1/data.bin` is that UTF-8 TED converted by the script; the code words and bitmap are still PHP's.
