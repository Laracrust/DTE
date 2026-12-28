//! Folio authorization files (CAF): parsing, storage, allocation and annulment.

mod annulment;
mod folio;
mod manager;
mod parser;

pub use folio::{Folio, FolioRange, MAX_EXPANDABLE_FOLIOS};
pub(crate) use manager::today;
pub use manager::{MAX_ALLOCATE_ATTEMPTS, allocate, annul_folios, find, store, store_file};
pub use parser::CafData;
