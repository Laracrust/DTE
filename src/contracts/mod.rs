//! The traits an application implements: what it feeds the package, and what it replaces.
//!
//! The package binds a default for [`IssuerResolver`], [`SenderResolver`],
//! [`CertificateResolver`] and [`TenantResolver`]; replace one with `singleton_as`.

mod certificate;
mod mailbox;
mod pdf;
mod resolvers;
mod sources;
mod token;

pub use certificate::{Certifiable, CertificateResolver};
pub use mailbox::{MailboxDriver, MimeMessageParser};
pub use pdf::PdfRenderer;
pub use resolvers::{IssuerResolver, SenderResolver, TenantResolver};
pub use sources::{Issuable, Itemable, Receivable};
pub use token::TokenProvider;
