//! In-memory schemas, tables, and row storage for ChronicleDB.
//!
//! Phase 3 provides a process-local catalog. On-disk persistence arrives later.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod column;
pub mod name;
pub mod table;

pub use catalog::Catalog;
pub use column::Column;
pub use name::{lookup_key, names_eq};
pub use table::{Row, Table};
