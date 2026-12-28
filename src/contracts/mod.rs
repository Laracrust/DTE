//! The traits an application implements: what it feeds the package, and what it replaces.
//!
//! The package binds a default for [`IssuerResolver`], [`SenderResolver`] and
//! [`TenantResolver`]; replace one with `singleton_as`.

mod mailbox;
mod pdf;
mod resolvers;
mod sources;
mod token;

pub use mailbox::{MailboxDriver, MimeMessageParser};
pub use pdf::PdfRenderer;
pub use resolvers::{IssuerResolver, SenderResolver, TenantResolver};
pub use sources::{Issuable, Itemable, Receivable};
pub use token::TokenProvider;
