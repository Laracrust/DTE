---
name: laracrust-dte-certification
description: "Use this skill to take an application through SII certification and into production with laracrust-dte. Only with a real digital certificate."
---

Follow [CERTIFICATION.md](https://github.com/Laracrust/DTE/blob/0.x/CERTIFICATION.md) phase by phase. Key points:

- `DTE_ENV=certification`, certification resolution date and number, a real certificate, CAFs from the certification portal; `laravel dte:purge` to start clean.
- `for_test_case("NNNNNNN-N")` on each test set document.
- Books with `IecvBook`, mail with `dte:fetch-mailbox --sender=sii_dte_intercambio@sii.cl`, PDFs with `dte.pdf()`.
- Purge before switching to `production`, where `dte:purge` is refused.
- SII certifies each issuer, not the crate: every company runs this process with its own data. Verify every SII answer.
