//! Schemas, tables, and persistent heap metadata for ChronicleDB.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod column;
pub mod heap;
pub mod name;
pub mod persist;
pub mod table;

pub use catalog::Catalog;
pub use column::Column;
pub use heap::{delete_record, insert_row, scan_table, update_row};
pub use name::{lookup_key, names_eq};
pub use persist::{load_catalog, save_catalog};
pub use table::{Row, Table};
