//! Query planning and execution for ChronicleDB.
//!
//! Phase 8 introduced logical/physical plans and `EXPLAIN`. Phase 9–10 wrap
//! statement execution in transactions, table locks, and WAL-backed commits.
//! Phase 11 adds nested-loop joins and hash aggregates (`GROUP BY`).

#![forbid(unsafe_code)]

pub mod eval;
pub mod execute;
pub mod executor;
pub mod plan;

pub use eval::{
    compare_values, eval_constant, eval_expr, eval_expr_flat, eval_expr_parts, predicate_matches,
    predicate_matches_parts, RowPart,
};
pub use executor::{execute_statement, ExecResult};
pub use plan::{explain_physical, optimize, PhysicalPlan};
