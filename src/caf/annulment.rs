//! Annulment and restoration of folios, under a row lock.

use laravel::db::{self, Json};
use laravel::model::update;
use laravel::time::Timestamp;

use super::{Folio, FolioRange};
use crate::enums::DteType;
use crate::error::DteError;
use crate::events::{CafDepleted, CafFoliosAnnuled, CafFoliosRestored};
use crate::models::SiiCaf;

impl SiiCaf {
    /// Returns the folio bookkeeping of the row.
    #[must_use]
    pub fn folios(&self) -> Folio {
        let annulled: Vec<FolioRange> = self
            .folio_annuled
            .iter()
            .flat_map(|Json(ranges)| ranges.iter().copied().map(FolioRange::from))
            .collect();

        Folio::new(
            self.folio_from,
            self.folio_to,
            self.folio_current,
            &annulled,
        )
    }

    /// Annuls folios that were not handed out, all or none.
    ///
    /// The row is locked and read again first. The CAF is flagged as depleted when nothing is
    /// left. [`CafFoliosAnnuled`], and [`CafDepleted`] when nothing is left, run after the
    /// commit. The annulment is local: nothing is reported to SII.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::FolioOutOfRange`], [`DteError::FolioAlreadyAllocated`],
    /// [`DteError::FolioAlreadyAnnulled`] or [`DteError::InvalidFolios`], writing nothing; fails
    /// when the row can't be read or written.
    pub async fn annul_folios(
        &mut self,
        folios: &[FolioRange],
        reason: &str,
    ) -> laravel::Result<()> {
        self.annul(folios, reason, true).await
    }

    /// Like [`annul_folios`](Self::annul_folios), but also accepts folios already handed out.
    ///
    /// # Errors
    ///
    /// Those of [`annul_folios`](Self::annul_folios), except for handed-out folios.
    pub async fn annul_used_folios(
        &mut self,
        folios: &[FolioRange],
        reason: &str,
    ) -> laravel::Result<()> {
        self.annul(folios, reason, false).await
    }

    /// Takes folios back from the annulled ones, locally.
    ///
    /// A CAF with folios again stops being depleted. [`CafFoliosRestored`] runs after the
    /// commit.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidFolios`] for a range too large to list; fails when the row
    /// can't be read or written. Nothing is written then.
    pub async fn restore_folios(&mut self, folios: &[FolioRange]) -> laravel::Result<()> {
        let restored = FolioRange::expand(folios)?;
        let id = self.id;

        let result = db::transaction(async |_| {
            let mut caf = Self::query().lock_for_update().find_or_fail(id).await?;
            let mut state = caf.folios();
            state.restore(folios);

            caf.save_folios(&state).await?;
            CafFoliosRestored {
                caf: caf.clone(),
                folios: restored.clone(),
            }
            .dispatch()
            .await?;

            Ok(caf)
        })
        .await;

        match result {
            Ok(caf) => {
                *self = caf;
                Ok(())
            }
            Err(error) => {
                tracing::error!(
                    flow = "folio-restore",
                    caf_id = id,
                    folios = ?restored,
                    %error,
                    "CAF folio restore failed, rolling back to the pre-restore state."
                );
                Err(error)
            }
        }
    }

    /// Annuls under a row lock and reports a rollback.
    async fn annul(
        &mut self,
        folios: &[FolioRange],
        reason: &str,
        refuses_allocated: bool,
    ) -> laravel::Result<()> {
        let listed = FolioRange::expand(folios)?;
        let id = self.id;

        let result = db::transaction(async |_| {
            let mut caf = Self::query().lock_for_update().find_or_fail(id).await?;
            let mut state = caf.folios();

            refuse_unannullable(&state, &listed, refuses_allocated)?;
            state.annul(folios);
            caf.save_folios(&state).await?;

            CafFoliosAnnuled {
                caf: caf.clone(),
                folios: listed.clone(),
            }
            .dispatch()
            .await?;

            if state.is_exhausted() {
                CafDepleted {
                    issuer: caf.issuer.clone(),
                    document_type: caf.dte_type()?,
                }
                .dispatch()
                .await?;
            }

            Ok(caf)
        })
        .await;

        match result {
            Ok(caf) => {
                *self = caf;
                Ok(())
            }
            Err(error) => {
                tracing::error!(
                    flow = "folio-annulment",
                    caf_id = id,
                    folios = ?listed,
                    reason,
                    %error,
                    "CAF folio annulment failed, rolling back to the pre-annul state."
                );
                Err(error)
            }
        }
    }

    /// Returns the kind of document the folios are for.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::UnknownDocumentType`] for a code SII does not define.
    pub fn dte_type(&self) -> Result<DteType, DteError> {
        DteType::from_code(u32::from(self.document_type))
            .ok_or(DteError::UnknownDocumentType(self.document_type))
    }

    /// Writes the pointer and annulled ranges, and whether anything is left.
    pub(super) async fn save_folios(&mut self, state: &Folio) -> laravel::Result<()> {
        let annulled: Vec<[u32; 2]> = state
            .annulled()
            .iter()
            .map(|range| [range.from, range.to])
            .collect();
        let depleted_at: Option<Timestamp> = match self.depleted_at {
            _ if !state.is_exhausted() => None,
            None => Some(laravel::now().timestamp()),
            stamped => stamped,
        };

        update!(self {
            folio_current: state.current,
            folio_annuled: Some(Json(annulled)),
            depleted_at,
        })
        .await?;

        Ok(())
    }
}

/// Refuses the first folio that is out of range, handed out (when asked) or annulled.
fn refuse_unannullable(
    state: &Folio,
    folios: &[u32],
    refuses_allocated: bool,
) -> Result<(), DteError> {
    for &folio in folios {
        if !state.is_in_range(folio) {
            return Err(DteError::FolioOutOfRange(format!(
                "The folio [{folio}] is out of the CAF range."
            )));
        }

        if refuses_allocated && !state.is_allocatable(folio) {
            return Err(DteError::FolioAlreadyAllocated(format!(
                "The folio [{folio}] was already allocated."
            )));
        }

        if state.is_annulled(folio) {
            return Err(DteError::FolioAlreadyAnnulled(format!(
                "The folio [{folio}] was already annulled."
            )));
        }
    }

    Ok(())
}
