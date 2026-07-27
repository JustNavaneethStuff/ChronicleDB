//! Shared primitives for ChronicleDB.
//!
//! This crate holds identifiers, scalar values, and the top-level error type
//! used across the workspace. It must remain free of storage, SQL, and query
//! dependencies so layering stays acyclic.

#![forbid(unsafe_code)]

pub mod error;
pub mod ids;
pub mod value;

pub use error::{Error, Result};
pub use ids::{
    ColumnId, DatabaseId, IndexId, Lsn, PageId, RecordId, SlotId, TableId, TxnId, DEFAULT_PAGE_SIZE,
};
pub use value::{DataType, Value};
