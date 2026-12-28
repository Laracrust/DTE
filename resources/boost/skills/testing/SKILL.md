---
name: laracrust-dte-testing
description: "Use this skill when writing tests for application code that issues or receives Chilean tax documents with laracrust-dte."
---

```rust
testing::fake_company(&app);
let fake = DteFake::install(&app);
// ... code under test ...
fake.assert_created_for_times(DteType::Invoice, 1);
let dte = fake.last_created().unwrap();
```

- `DteFake` writes real rows to the test database and keeps `build()` from compiling. Use `refresh_database`.
- To compile, add `testing::fake_certificates(&app, None)` and `testing::create_fake_caf(&app, &rut, DteType::Invoice).await`.
- Uploads are faked in `testing`; SOAP refuses to run. Fake the HTTP client for SII answers and fake events to test listeners. Never call a `*.sii.cl` host.
