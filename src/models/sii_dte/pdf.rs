//! The printable form of a document.

use crate::models::SiiDte;
use crate::pdf::PdfBuilder;

impl SiiDte {
    /// Starts the PDF of this document.
    #[must_use]
    pub fn pdf(&self) -> PdfBuilder {
        PdfBuilder::new(self.clone())
    }
}
