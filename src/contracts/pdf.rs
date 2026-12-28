use async_trait::async_trait;

/// Turns the HTML of a document into a PDF.
#[async_trait]
pub trait PdfRenderer: Send + Sync {
    /// Returns the PDF bytes of `html`.
    ///
    /// # Errors
    ///
    /// Returns the failure of the renderer.
    async fn render(&self, html: &str) -> laravel::Result<Vec<u8>>;
}
