//! Ceding an invoice.

use super::SiiDte;
use crate::aec::AecCessionBuilder;

impl SiiDte {
    /// Starts a cession of this document: see [`AecCessionBuilder`].
    #[must_use]
    pub fn cede(&self) -> AecCessionBuilder {
        AecCessionBuilder::new(self.clone())
    }
}
