//! Printable documents and the PDF417 stamp.

mod builder;
mod document;
mod renderer;
pub mod ted;

pub use builder::PdfBuilder;
#[cfg(feature = "pdf")]
pub use renderer::FulgurRenderer;
pub(crate) use renderer::default_renderer;
