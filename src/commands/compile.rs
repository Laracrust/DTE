//! `dte:compile`: compiles one document.

use laravel::console::Console;
use laravel::console::clap;

use crate::models::SiiDte;

/// Compile a DTE XML from its model.
#[derive(clap::Parser)]
#[command(name = "dte:compile")]
pub struct CompileCommand {
    /// Key of the document
    dte_id: i64,
}

#[laravel::console::command]
impl CompileCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let dte = SiiDte::query()
            .use_write_connection()
            .find_or_fail(self.dte_id)
            .await?;

        crate::lifecycle::compile(dte).await?;
        console.info(format!("DTE [{}] compiled successfully.", self.dte_id));

        Ok(())
    }
}
