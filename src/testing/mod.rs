//! Helpers for application tests: a recording [`DteFake`] and fake company, certificate and CAF.
//!
//! Every helper changes only the given application, so nothing has to be restored afterwards.
//!
//! ```no_run
//! use laracrust_dte::builders::ReceiptBuilder;
//! use laracrust_dte::testing::{self, DteFake};
//! use laracrust_dte::Item;
//! use laravel::Application;
//!
//! # async fn example(app: Application) -> laravel::Result<()> {
//! testing::fake_company(&app);
//! let fake = DteFake::install(&app);
//!
//! ReceiptBuilder::new().add_item(Item::new("Bread", 1_190)).build().await?;
//!
//! fake.assert_created_times(1);
//! # Ok(())
//! # }
//! ```

mod fake;
mod fixtures;

pub use fake::DteFake;
pub use fixtures::{
    create_fake_caf, fake_certificates, fake_company, fake_digital_certificate, fake_issuer,
    no_certificates, use_company,
};
