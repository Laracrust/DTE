//! Constraint tables for documents, and the validation rules for CAF and certificate uploads.

mod caf;
mod certificate;
pub mod rules;

pub use caf::ValidCaf;
pub use certificate::ValidCertificate;
