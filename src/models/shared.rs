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
            /// # Errors
            ///
            /// Returns [`DteError::TerminalStatus`](crate::DteError::TerminalStatus) when the
            /// current status is final and differs, writing nothing; fails when the row can't be
            /// written.
            pub async fn transition_to(&mut self, status: $status) -> laravel::Result<()> {
                if self.status != status && self.status.is_terminal_state() {
                    return Err($crate::DteError::TerminalStatus.into());
                }

                laravel::model::update!(self { status }).await?;

                Ok(())
            }

            /// Matches rows in the given status.
            pub fn where_status(status: $status) -> laravel::db::Condition {
                Self::status.eq(status)
            }
        }
    };
}
