//! Credit and debit notes made from a stored document.

use crate::builders::{
    CorrectionTarget, CreditNote, CreditNoteBuilder, DebitNoteBuilder, DocumentBuilder, NoteKind,
};
use crate::casts::PayloadBlocks;
use crate::data::Item;
use crate::enums::DteType;
use crate::error::DteError;
use crate::models::{SiiDte, SiiDtePayload};

impl SiiDte {
    /// Annuls the document with a note and queues its compilation: a credit note is annulled by a
    /// debit note, anything else by a credit note.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::MissingPayload`], plus those of building the note.
    pub async fn annul(&self, reason: Option<&str>) -> laravel::Result<SiiDte> {
        if self.dte_type()? == DteType::CreditNote {
            let note = self.note_of(DebitNoteBuilder::new(), None).await?;

            return note.annul(self, reason).build().await;
        }

        let note = self.note_of(CreditNoteBuilder::new(), None).await?;

        note.annul(self, reason).build().await
    }

    /// Corrects the text of an invoice or liquidation with a credit note, which `change` may
    /// complete, and queues its compilation.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::UnsupportedCorrection`] for other kinds, plus those of building.
    pub async fn amend(
        &self,
        reason: Option<&str>,
        change: impl FnOnce(CreditNoteBuilder) -> CreditNoteBuilder,
    ) -> laravel::Result<SiiDte> {
        let kind = self.dte_type()?;

        if kind.is_not_amendable() {
            return Err(refuse(format!(
                "The document type [{}] cannot be amended. Text correction only applies to \
                 Facturas and Liquidaci\u{f3}n de Factura. Annul the document and reissue instead.",
                kind.label()
            )));
        }

        let note = self.note_of(CreditNoteBuilder::new(), None).await?;

        change(note.amend(self, reason)).build().await
    }

    /// Takes the amounts of `items` off with a credit note and queues its compilation.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::UnsupportedCorrection`] for credit notes and dispatch guides, plus
    /// those of building.
    pub async fn discount(
        &self,
        items: Vec<Item>,
        reason: Option<&str>,
    ) -> laravel::Result<SiiDte> {
        self.ensure_modifiable(
            DteType::CreditNote,
            "Cannot apply a discount to a Credit Note. Use surcharge() to add amounts.",
        )?;

        let note: DocumentBuilder<CreditNote> =
            self.note_of(CreditNoteBuilder::new(), Some(items)).await?;

        note.modify(self, reason).build().await
    }

    /// Adds the amounts of `items` with a debit note and queues its compilation.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::UnsupportedCorrection`] for debit notes and dispatch guides, plus
    /// those of building.
    pub async fn surcharge(
        &self,
        items: Vec<Item>,
        reason: Option<&str>,
    ) -> laravel::Result<SiiDte> {
        self.ensure_modifiable(
            DteType::DebitNote,
            "Cannot apply a surcharge to a Debit Note. Use discount() to reduce amounts.",
        )?;

        let note = self.note_of(DebitNoteBuilder::new(), Some(items)).await?;

        note.modify(self, reason).build().await
    }

    /// Refuses the kind the correction would undo, and dispatch guides.
    fn ensure_modifiable(&self, opposite: DteType, message: &str) -> laravel::Result<()> {
        match self.dte_type()? {
            kind if kind == opposite => Err(refuse(message.to_owned())),
            DteType::DispatchGuide => Err(refuse(
                "Dispatch Guides cannot be modified with credit/debit notes. Annul the associated \
                 invoice and reissue."
                    .to_owned(),
            )),
            _ => Ok(()),
        }
    }

    /// A note with the parties stored on this document, since the configuration may have changed,
    /// and `items`, or all of this document's.
    async fn note_of<K: NoteKind>(
        &self,
        mut note: DocumentBuilder<K>,
        items: Option<Vec<Item>>,
    ) -> laravel::Result<DocumentBuilder<K>> {
        let blocks = self.stored_blocks().await?;

        if let Some(issuer) = blocks.header_issuer {
            note = note.issued_by(issuer);
        }
        if let Some(receiver) = blocks.header_receiver {
            note = note.received_by(receiver);
        }

        for item in items.unwrap_or(blocks.detail_items.items) {
            note = note.add_item(item);
        }

        Ok(note)
    }

    /// The blocks of the payload row.
    async fn stored_blocks(&self) -> laravel::Result<PayloadBlocks> {
        let payload = SiiDtePayload::query()
            .use_write_connection()
            .filter(SiiDtePayload::sii_dte_id.eq(self.id))
            .first()
            .await?;

        Ok(payload.ok_or(DteError::MissingPayload)?.blocks())
    }
}

/// The error of a correction that does not apply.
fn refuse(message: String) -> laravel::Error {
    DteError::UnsupportedCorrection(message).into()
}

impl From<SiiDte> for CorrectionTarget {
    /// Corrects a stored document.
    fn from(dte: SiiDte) -> Self {
        Self::from(&dte)
    }
}
