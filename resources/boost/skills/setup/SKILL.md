---
name: laracrust-dte-setup
description: "Use this skill to install and configure laracrust-dte in a Laravel Rust application: provider, company, certificate, CAF, scheduler and mailbox."
---

## Install

`cargo add laracrust-dte`, with `--no-default-features --features postgres` or `mysql` to match the database, plus `pdf`, `imap` or `ses` as needed. Add `DteServiceProvider` in `with_providers`, then `laravel migrate`.

## Company and certificate

Set `config.section_mut::<DteConfig>().company = Some(CompanyData::new(issuer).sender_rut(rut))` in `with_config`, or bind `IssuerResolver` and `SenderResolver` with `singleton_as` for data kept in the database. The default certificate resolver reads `certificate.disk` + `certificate.path` with `certificate.password`; bind `CertificateResolver` for several signers.

## Development assets

`laravel dte:make-fake-cert`, then `laravel dte:make-fake-caf --db --type=33` (one run per document type). Real CAFs are downloaded by hand from SII and loaded with `caf::store` or `caf::store_file`, after validating uploads with `ValidCaf` and `ValidCertificate`.

## Schedule

`dte:check-cafs`, `dte:pack-ready`, `dte:poll-track-status`, `dte:fetch-mailbox`, `dte:reject-phantom-invoices` (and `dte:poll-iecv-status` for books), each with `without_overlapping()`, a shared cache store, and a running queue worker.

## Mailbox

`DTE_MAILBOX_DRIVER` is `imap`, `google`, `microsoft` or `aws_ses`. Automatic sending to receivers needs an `ExchangeDirectory` binding, since SII publishes no address service.
