use laracrust_rut::{Generator, Rut};

/// A random company RUT for factories.
pub(crate) fn company_rut() -> Rut {
    Generator::default().as_companies().make_one()
}

/// Adds `transition_to` and the PHP status scopes to a model with a `status` column.
macro_rules! status_model {
    ($model:ident, $status:ty) => {
        impl $model {
            /// Saves the new status.
            ///
            /// The stored row decides, not this instance, and the write applies only while the
            /// row is still as it was read.
            ///
            /// # Errors
            ///
            /// Returns [`DteError::TerminalStatus`](crate::DteError::TerminalStatus) when the
            /// stored status is final and differs, and
            /// [`DteError::AlreadyProcessing`](crate::DteError::AlreadyProcessing) when it changed
            /// while being written, writing nothing; fails when the row can't be read or written.
            pub async fn transition_to(&mut self, status: $status) -> laravel::Result<()> {
                // Boxed: every caller would otherwise carry this future on its stack.
                Box::pin(async move {
                    let stored = Self::query()
                        .use_write_connection()
                        .find_or_fail(self.id)
                        .await?;

                    if stored.status != status {
                        if stored.status.is_terminal_state() {
                            return Err($crate::DteError::TerminalStatus.into());
                        }

                        let unchanged = Self::query()
                            .filter(Self::id.eq(self.id) & Self::status.eq(stored.status));

                        if laravel::model::update!(unchanged { status }).await? < 1 {
                            return Err($crate::DteError::AlreadyProcessing.into());
                        }
                    }

                    self.status = status;

                    Ok(())
                })
                .await
            }

            /// Matches rows in the given status.
            pub fn where_status(status: $status) -> laravel::db::Condition {
                Self::status.eq(status)
            }
        }
    };
}
