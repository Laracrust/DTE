//! Digital certificates that sign documents and authenticate against SII.

mod digital;
mod resolver;

pub use digital::DigitalCertificate;
pub(crate) use resolver::DiskCertificateResolver;
