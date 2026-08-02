//! Physical plans chosen by the optimizer.

use chronicle_common::{PageId, Value};
use chronicle_sql::{Expr, JoinType, OrderBy, SelectItem};

use super::logical::AggOutput;

/// Physical operators executed by volcano-style iterators.
#[derive(Debug, Clone)]
pub enum PhysicalPlan {
    /// Sequential heap scan.
    SeqScan {
        /// Table name.
        table: String,
        /// Optional SQL alias used for qualification.
        alias: Option<String>,
    },
    /// Point lookup through a unique/non-unique index (equality).
    IndexLookup {
        /// Table name.
        table: String,
        /// Optional SQL alias.
        alias: Option<String>,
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
        /// Optional SQL alias.
        alias: Option<String>,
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
    /// Nested-loop inner join.
    NestedLoopJoin {
        /// Left input.
        left: Box<PhysicalPlan>,
        /// Right input.
        right: Box<PhysicalPlan>,
        /// Join type.
        join_type: JoinType,
        /// ON predicate.
        on: Expr,
        /// Left bind name.
        left_bind: String,
        /// Right bind name.
        right_bind: String,
        /// Left catalog table.
        left_table: String,
        /// Right catalog table.
        right_table: String,
    },
    /// Hash aggregate.
    Aggregate {
        /// Child plan.
        input: Box<PhysicalPlan>,
        /// GROUP BY expressions.
        group_by: Vec<Expr>,
        /// Output columns.
        output: Vec<AggOutput>,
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
        PhysicalPlan::SeqScan { table, alias } => match alias {
            Some(a) => format!("{pad}SeqScan on {table} AS {a}\n"),
            None => format!("{pad}SeqScan on {table}\n"),
        },
        PhysicalPlan::IndexLookup {
            table,
            index,
            key,
            alias,
            ..
        } => match alias {
            Some(a) => format!("{pad}IndexLookup on {table} AS {a} using {index} key={key}\n"),
            None => format!("{pad}IndexLookup on {table} using {index} key={key}\n"),
        },
        PhysicalPlan::IndexRange {
            table,
            index,
            start,
            end,
            alias,
            ..
        } => match alias {
            Some(a) => format!(
                "{pad}IndexRange on {table} AS {a} using {index} start={start:?} end={end:?}\n"
            ),
            None => {
                format!("{pad}IndexRange on {table} using {index} start={start:?} end={end:?}\n")
            }
        },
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
        PhysicalPlan::NestedLoopJoin {
            left,
            right,
            left_table,
            right_table,
            ..
        } => format!(
            "{pad}NestedLoopJoin Inner {left_table} ⋈ {right_table}\n{}{}",
            format_plan(left, indent + 1),
            format_plan(right, indent + 1)
        ),
        PhysicalPlan::Aggregate {
            input,
            group_by,
            output,
        } => format!(
            "{pad}Aggregate group_by={} output={}\n{}",
            group_by.len(),
            output.len(),
            format_plan(input, indent + 1)
        ),
    }
}
