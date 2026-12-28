//! The fluent builder of a document's PDF.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use laracrust_rut::Rut;
use laravel::http::Response;
use laravel::storage::{self, Disk};
use laravel::time::Timestamp;
use laravel::view::{View, view};
use serde::Serialize;
use serde_json::Value;

use super::document::view_data;
use super::ted::{Pdf417Encoder, Pdf417Renderer, extract_ted};
use crate::config::DteConfig;
use crate::contracts::PdfRenderer;
use crate::data::PdfData;
use crate::error::DteError;
use crate::lifecycle;
use crate::models::{SiiDte, SiiDtePayload};

/// Data columns of the stamp on a Letter page; the encoder's 9 make it as tall as wide.
const LETTER_COLUMNS: usize = 15;

/// Largest size of the printed stamp, in CSS pixels (about 9 by 4 cm).
const STAMP_BOX: (f64, f64) = (340.0, 150.0);

/// Draws, stores and serves the PDF of one document; start it with [`SiiDte::pdf`].
///
/// A pending document without signed XML is compiled first. The application replaces the view
/// (`resources/views/vendor/dte/pdf/document.html`) or the [`PdfRenderer`] binding; the latter
/// stands for PHP `customize`.
#[derive(Debug, Clone)]
pub struct PdfBuilder {
    dte: SiiDte,
    disk: Option<String>,
    path: Option<String>,
    force: bool,
    cedible: bool,
    ted_columns: Option<usize>,
    ted_error_correction_level: Option<u8>,
}

impl PdfBuilder {
    /// Starts a PDF with the configured disk, path and stamp settings.
    pub(crate) fn new(dte: SiiDte) -> Self {
        Self {
            dte,
            disk: None,
            path: None,
            force: false,
            cedible: false,
            ted_columns: None,
            ted_error_correction_level: None,
        }
    }

    /// Stores the file on this disk instead of the configured one.
    #[must_use]
    pub fn disk(mut self, disk: impl Into<String>) -> Self {
        self.disk = Some(disk.into());
        self
    }

    /// Stores the file at this path instead of one made from the document; PHP `as`.
    #[must_use]
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Whether [`generate`](Self::generate) rewrites an existing file.
    #[must_use]
    pub fn force(mut self, force: bool) -> Self {
        self.force = force;
        self
    }

    /// Whether to print the transferable copy, with the receipt of Law 19.983. Only invoices,
    /// exempt invoices and dispatch guides have one.
    #[must_use]
    pub fn cedible(mut self, cedible: bool) -> Self {
        self.cedible = cedible;
        self
    }

    /// Sets the data columns of the stamp, from 1 to 30. The default 15 suits Letter; PHP keeps
    /// the encoder's 9, which makes a taller stamp.
    #[must_use]
    pub fn ted_columns(mut self, columns: usize) -> Self {
        self.ted_columns = Some(columns);
        self
    }

    /// Sets the error correction level of the stamp, from 0 to 8 (default 5).
    #[must_use]
    pub fn ted_error_correction_level(mut self, level: u8) -> Self {
        self.ted_error_correction_level = Some(level);
        self
    }

    /// Returns the view of the configured name for this kind of document.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidInput`] when there is no XML and the document cannot be
    /// compiled, [`DteError::InvalidTed`] or [`DteError::InvalidBarcodeOption`] when the stamp
    /// cannot be drawn, and the errors of compiling.
    pub async fn view(&self) -> laravel::Result<View> {
        let name = {
            let config = laravel::config();
            let views = &config.section::<DteConfig>().pdf.views;

            views
                .get(&self.dte.document_type.to_string())
                .or_else(|| views.get("default"))
                .cloned()
                .unwrap_or_else(|| "dte::pdf.document".to_owned())
        };

        self.view_with(&name, ()).await
    }

    /// Like [`view`](Self::view), with another view and variables that replace the default ones.
    ///
    /// `data` serializes to a map, or to nothing for `()`.
    ///
    /// # Errors
    ///
    /// Those of [`view`](Self::view), and [`DteError::InvalidInput`] when `data` is not a map.
    pub async fn view_with(&self, name: &str, data: impl Serialize) -> laravel::Result<View> {
        let (dte, payload, xml) = self.compiled().await?;
        let iva_rate = laravel::config().section::<DteConfig>().iva_rate()?;
        let mut variables = view_data(&dte, &payload.blocks(), iva_rate);

        let (barcode, width, height) = self.barcode(&xml)?;

        variables["barcode"] = Value::String(barcode);
        variables["barcode_width"] = width.into();
        variables["barcode_height"] = height.into();
        variables["cedible"] = Value::Bool(self.cedible);

        match serde_json::to_value(data)? {
            Value::Null => {}
            Value::Object(extra) => {
                if let Value::Object(variables) = &mut variables {
                    variables.extend(extra);
                }
            }
            _ => return Err(DteError::InvalidInput("View data must be a map.".to_owned()).into()),
        }

        Ok(view(name, variables))
    }

    /// Returns the PDF bytes without storing them.
    ///
    /// # Errors
    ///
    /// Those of [`view`](Self::view), and [`DteError::PdfUnavailable`] without a renderer.
    pub async fn binary(&self) -> laravel::Result<Vec<u8>> {
        let html = self.view().await?.render()?.into_string();

        laravel::resolve::<dyn PdfRenderer>()
            .await?
            .render(&html)
            .await
    }

    /// Stores the PDF, unless the file exists and [`force`](Self::force) is off.
    ///
    /// # Errors
    ///
    /// Those of [`binary`](Self::binary), and the failures of the disk.
    pub async fn generate(&self) -> laravel::Result<PdfData> {
        // The folio is part of the file name, so a document without one is compiled first.
        let dte = match self.dte.folio {
            Some(_) => self.dte.clone(),
            None => self.compiled().await?.0,
        };
        let (disk, data) = self.location(&dte)?;

        if self.force || !disk.exists(&data.path).await? {
            disk.put(&data.path, self.binary().await?).await?;
        }

        Ok(data)
    }

    /// Returns the public URL of the stored file, generating it when missing.
    ///
    /// # Errors
    ///
    /// Those of [`generate`](Self::generate), and a disk without URLs.
    pub async fn url(&self) -> laravel::Result<String> {
        let data = self.generate().await?;

        storage::disk(&data.disk)?.url(&data.path).await
    }

    /// Returns a signed URL that stops working at `expiration`, generating the file when missing.
    ///
    /// # Errors
    ///
    /// Those of [`generate`](Self::generate), and a disk that cannot sign URLs.
    pub async fn temporary_url(&self, expiration: Timestamp) -> laravel::Result<String> {
        let data = self.generate().await?;

        storage::disk(&data.disk)?
            .temporary_url(&data.path, expiration)
            .await
    }

    /// Removes the stored file; a missing file is not an error.
    ///
    /// # Errors
    ///
    /// Fails when the row or the disk cannot be reached.
    pub async fn delete(&self) -> laravel::Result<()> {
        let dte = self.fresh().await?;
        let (disk, data) = self.location(&dte)?;

        disk.delete(&data.path).await
    }

    /// Returns a response that shows the PDF in the browser; `Ok(dte.pdf().response().await?)`
    /// is what a handler returns.
    ///
    /// # Errors
    ///
    /// Those of [`binary`](Self::binary).
    pub async fn response(&self) -> laravel::Result<Response> {
        self.to_response("inline", None).await
    }

    /// Returns a response that saves the PDF, as `name` or a name made from the document.
    ///
    /// # Errors
    ///
    /// Those of [`binary`](Self::binary).
    pub async fn download(&self, name: Option<&str>) -> laravel::Result<Response> {
        self.to_response("attachment", name).await
    }

    /// Renders the PDF into a response with the given disposition.
    async fn to_response(&self, kind: &str, name: Option<&str>) -> laravel::Result<Response> {
        let bytes = self.binary().await?;
        let name = match name {
            Some(name) => name.to_owned(),
            None => unique_name(&self.fresh().await?),
        };
        // A quote or a control character would end the header value early.
        let name: String = name
            .chars()
            .map(|character| match character {
                '"' | '\\' | '/' => '_',
                ' '..='~' => character,
                _ => '_',
            })
            .collect();

        Ok(Response::new(bytes)
            .with_header("Content-Type", "application/pdf")
            .with_header(
                "Content-Disposition",
                format!("{kind}; filename=\"{name}\""),
            ))
    }

    /// The stored row, or the given one when it was never saved.
    async fn fresh(&self) -> laravel::Result<SiiDte> {
        let stored = SiiDte::query()
            .use_write_connection()
            .filter(SiiDte::id.eq(self.dte.id))
            .first()
            .await?;

        Ok(stored.unwrap_or_else(|| self.dte.clone()))
    }

    /// The document with its payload and signed XML, compiling a pending one.
    async fn compiled(&self) -> laravel::Result<(SiiDte, SiiDtePayload, String)> {
        let missing = || {
            DteError::InvalidInput("The DTE must have an XML payload to generate a PDF.".to_owned())
        };
        let mut dte = self.fresh().await?;
        let query = || {
            SiiDtePayload::query()
                .use_write_connection()
                .filter(SiiDtePayload::sii_dte_id.eq(self.dte.id))
                .first()
        };
        let mut payload = query().await?.ok_or_else(missing)?;

        if payload.xml.is_none() && dte.status.is_compilable() {
            dte = lifecycle::compile(dte).await?;
            payload = query().await?.ok_or_else(missing)?;
        }

        let xml = payload.xml.clone().ok_or_else(missing)?;

        Ok((dte, payload, xml))
    }

    /// The stamp of `xml` as a PNG data URI, and the size that fits it in [`STAMP_BOX`] without
    /// distorting it: Fulgur does not size an image from its pixels.
    fn barcode(&self, xml: &str) -> Result<(String, u32, u32), DteError> {
        let mut encoder =
            Pdf417Encoder::default().with_columns(self.ted_columns.unwrap_or(LETTER_COLUMNS))?;

        if let Some(level) = self.ted_error_correction_level {
            encoder = encoder.with_security_level(level)?;
        }

        let png = Pdf417Renderer::default().render(&encoder.encode(&extract_ted(xml)?)?)?;
        // A PNG stores its width and height as big-endian words at bytes 16 and 20.
        let side = |from: usize| {
            png.get(from..from + 4)
                .and_then(|bytes| bytes.try_into().ok())
                .map_or(1.0, |bytes| f64::from(u32::from_be_bytes(bytes).max(1)))
        };
        let (width, height) = (side(16), side(20));
        let scale = (STAMP_BOX.0 / width).min(STAMP_BOX.1 / height);

        Ok((
            format!("data:image/png;base64,{}", STANDARD.encode(&png)),
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        ))
    }

    /// The disk and path of the file of `dte`.
    fn location(&self, dte: &SiiDte) -> laravel::Result<(Disk, PdfData)> {
        let config = laravel::config();
        let pdf = &config.section::<DteConfig>().pdf;
        let disk = self
            .disk
            .clone()
            .or_else(|| pdf.disk.clone())
            .unwrap_or_else(|| config.filesystems.default.clone());
        let path = self
            .path
            .clone()
            .unwrap_or_else(|| format!("{}/{}", pdf.prefix.trim_matches('/'), unique_name(dte)));

        Ok((storage::disk(&disk)?, PdfData { disk, path }))
    }
}

/// `{issuer}_{type}_{folio}_{created}.pdf`, unique per document.
fn unique_name(dte: &SiiDte) -> String {
    format!(
        "{}_{}_{}_{}.pdf",
        Rut::format_basic(&dte.issuer),
        dte.document_type,
        dte.folio.map(|folio| folio.to_string()).unwrap_or_default(),
        dte.created_at
            .map(|created| created.strftime("%Y-%m-%d_%H%M%S").to_string())
            .unwrap_or_default(),
    )
}
