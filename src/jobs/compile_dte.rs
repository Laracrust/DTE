//! Compilation on the queue.

use laravel::queue::{Queueable, job};

use crate::models::SiiDte;

/// Compiles a document: see [`compile`](crate::lifecycle::compile).
#[derive(Queueable)]
pub struct CompileDte {
    /// Key of the document.
    pub dte_id: i64,
}

#[job]
impl CompileDte {
    async fn handle(self) -> laravel::Result<()> {
        let dte = SiiDte::query()
            .use_write_connection()
            .find_or_fail(self.dte_id)
            .await?;

        crate::lifecycle::compile(dte).await?;

        Ok(())
    }
}
