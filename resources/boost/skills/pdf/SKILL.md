---
name: laracrust-dte-pdf
description: "Use this skill when generating, showing, downloading, customizing or deleting the PDF of a Chilean tax document with laracrust-dte."
---

Needs the `pdf` feature and fonts on the machine (or your own `PdfRenderer` binding).

- `dte.pdf().generate()` stores the file (kept unless `force(true)`), `binary()` returns bytes, `view()` renders the HTML, `download(name)` and `response()` return it from a handler, `url()`, `temporary_url(at)`, `delete()`.
- `disk(..)`, `path(..)`, `cedible(true)`, `ted_columns(..)`, `ted_error_correction_level(..)`.
- A pending document is compiled first, which takes a folio; drafts are never compiled.
- Override `resources/views/vendor/dte/pdf/document.html` (MiniJinja), or set `pdf.views` per document type.
- Do not send PDFs to thermal printers.
