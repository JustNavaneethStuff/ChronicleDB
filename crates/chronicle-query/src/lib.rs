//! Query planning and execution for ChronicleDB.
//!
//! Phase 8 introduces logical/physical plans, volcano-style iterators, index
//! access paths, and `EXPLAIN`.

#![forbid(unsafe_code)]

pub mod eval;
pub mod execute;
pub mod executor;
pub mod plan;

pub use eval::{compare_values, eval_constant, eval_expr, predicate_matches};
pub use executor::{execute_statement, ExecResult};
pub use plan::{explain_physical, optimize, PhysicalPlan};
