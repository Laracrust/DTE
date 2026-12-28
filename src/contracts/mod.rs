//! The traits an application implements: what it feeds the package, and what it replaces.
//!
//! The package binds a default for [`IssuerResolver`], [`SenderResolver`],
//! [`CertificateResolver`], [`TenantResolver`] and [`DocumentStore`]; replace one with `singleton_as`.

mod certificate;
mod exchange;
mod mailbox;
mod pdf;
mod resolvers;
mod sources;
mod store;
mod token;

pub use certificate::{Certifiable, CertificateResolver};
pub use exchange::ExchangeDirectory;
pub use mailbox::{MailboxDriver, MimeMessageParser};
pub use pdf::PdfRenderer;
pub use resolvers::{IssuerResolver, SenderResolver, TenantResolver};
pub use sources::{Issuable, Itemable, Receivable};
pub use store::{DocumentStore, NewDocument};
pub use token::TokenProvider;
