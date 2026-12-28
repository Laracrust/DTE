//! Annulling the folio of a document.

use crate::error::DteError;
use crate::models::{SiiCaf, SiiDte};

impl SiiDte {
    /// Annuls the folio of this document on its CAF, even below the CAF pointer. The annulment is
    /// local: nothing is reported to SII. The document itself does not change.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidFolios`] without a folio, [`DteError::CafNotFound`] without a
    /// CAF, and those of [`SiiCaf::annul_used_folios`].
    pub async fn annul_folio(&self, reason: &str) -> laravel::Result<()> {
        let folio = self
            .folio
            .ok_or_else(|| DteError::InvalidFolios("The DTE has no folio to annul.".to_owned()))?;
        let caf = match self.sii_caf_id {
            Some(id) => SiiCaf::query().filter(SiiCaf::id.eq(id)).first().await?,
            None => None,
        };
        let mut caf = caf.ok_or_else(|| {
            DteError::CafNotFound(format!("No CAF is set for the document [{}].", self.id))
        })?;

        caf.annul_used_folios(&[folio.into()], reason).await
    }
}
