//! Query planning and execution for ChronicleDB.
//!
//! Phase 8 introduced logical/physical plans and `EXPLAIN`. Phase 9 wraps
//! statement execution in transactions with table-level locks.

#![forbid(unsafe_code)]

pub mod eval;
pub mod execute;
pub mod executor;
pub mod plan;

pub use eval::{compare_values, eval_constant, eval_expr, predicate_matches};
pub use executor::{execute_statement, ExecResult};
pub use plan::{explain_physical, optimize, PhysicalPlan};
