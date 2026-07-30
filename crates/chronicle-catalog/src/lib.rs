//! Schemas, tables, and persistent heap metadata for ChronicleDB.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod column;
pub mod heap;
pub mod index_maint;
pub mod index_meta;
pub mod name;
pub mod persist;
pub mod table;

pub use catalog::Catalog;
pub use column::Column;
pub use heap::{delete_record, fetch_row, insert_row, scan_table, update_row};
pub use index_maint::{check_unique_key, index_delete, index_insert};
pub use index_meta::TableIndex;
pub use name::{lookup_key, names_eq};
pub use persist::{load_catalog, save_catalog};
pub use table::{Row, Table};
