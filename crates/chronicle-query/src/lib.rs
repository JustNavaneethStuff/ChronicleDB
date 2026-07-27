//! Query planning and execution for ChronicleDB.
//!
//! Phase 3 provides a direct in-memory executor for `CREATE TABLE`, `INSERT`,
//! and `SELECT`. Logical/physical planning arrives in Phase 8.

#![forbid(unsafe_code)]

pub mod eval;
pub mod executor;

pub use eval::{compare_values, eval_constant, eval_expr, predicate_matches};
pub use executor::{execute_statement, ExecResult};
