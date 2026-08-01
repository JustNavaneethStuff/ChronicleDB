//! Physical plans chosen by the optimizer.

use chronicle_common::{PageId, Value};
use chronicle_sql::{Expr, OrderBy, SelectItem};

/// Physical operators executed by volcano-style iterators.
#[derive(Debug, Clone)]
pub enum PhysicalPlan {
    /// Sequential heap scan.
    SeqScan {
        /// Table name.
        table: String,
    },
    /// Point lookup through a unique/non-unique index (equality).
    IndexLookup {
        /// Table name.
        table: String,
        /// Index name.
        index: String,
        /// Index root page.
        root: PageId,
        /// Equality key.
        key: Value,
    },
    /// Inclusive range scan through an index, then heap fetch.
    IndexRange {
        /// Table name.
        table: String,
        /// Index name.
        index: String,
        /// Index root page.
        root: PageId,
        /// Inclusive lower bound.
        start: Option<Value>,
        /// Inclusive upper bound.
        end: Option<Value>,
    },
    /// Filter residual predicate.
    Filter {
        /// Child plan.
        input: Box<PhysicalPlan>,
        /// Predicate.
        predicate: Expr,
    },
    /// Sort.
    Sort {
        /// Child plan.
        input: Box<PhysicalPlan>,
        /// Sort keys.
        keys: Vec<OrderBy>,
    },
    /// Limit/offset.
    Limit {
        /// Child plan.
        input: Box<PhysicalPlan>,
        /// Offset expression.
        offset: Option<Expr>,
        /// Limit expression.
        limit: Option<Expr>,
    },
    /// Projection.
    Project {
        /// Child plan.
        input: Box<PhysicalPlan>,
        /// SELECT items.
        items: Vec<SelectItem>,
    },
}

/// Formats a physical plan tree for `EXPLAIN`.
#[must_use]
pub fn explain_physical(plan: &PhysicalPlan) -> String {
    format_plan(plan, 0)
}

fn format_plan(plan: &PhysicalPlan, indent: usize) -> String {
    let pad = "  ".repeat(indent);
    match plan {
        PhysicalPlan::SeqScan { table } => format!("{pad}SeqScan on {table}\n"),
        PhysicalPlan::IndexLookup {
            table, index, key, ..
        } => format!("{pad}IndexLookup on {table} using {index} key={key}\n"),
        PhysicalPlan::IndexRange {
            table,
            index,
            start,
            end,
            ..
        } => format!("{pad}IndexRange on {table} using {index} start={start:?} end={end:?}\n"),
        PhysicalPlan::Filter { input, .. } => {
            format!("{pad}Filter\n{}", format_plan(input, indent + 1))
        }
        PhysicalPlan::Sort { input, keys } => format!(
            "{pad}Sort keys={}\n{}",
            keys.len(),
            format_plan(input, indent + 1)
        ),
        PhysicalPlan::Limit { input, .. } => {
            format!("{pad}Limit\n{}", format_plan(input, indent + 1))
        }
        PhysicalPlan::Project { input, items } => format!(
            "{pad}Project items={}\n{}",
            items.len(),
            format_plan(input, indent + 1)
        ),
    }
}
