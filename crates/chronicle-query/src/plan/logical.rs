//! Logical plans for single-table SELECT.

use chronicle_catalog::Table;
use chronicle_common::{Error, Result};
use chronicle_sql::{Expr, OrderBy, SelectItem, SelectStmt};

/// Logical operators for a SELECT query (bottom-up tree via nesting).
#[derive(Debug, Clone)]
pub enum LogicalPlan {
    /// Full table scan producing base rows.
    Scan {
        /// Table name (case-preserved).
        table: String,
    },
    /// Filter rows with a predicate.
    Filter {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// WHERE expression.
        predicate: Expr,
    },
    /// Sort rows.
    Sort {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// ORDER BY keys.
        keys: Vec<OrderBy>,
    },
    /// Skip then take.
    Limit {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// OFFSET value expression (optional).
        offset: Option<Expr>,
        /// LIMIT value expression (optional).
        limit: Option<Expr>,
    },
    /// Project output columns.
    Project {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// SELECT list.
        items: Vec<SelectItem>,
    },
}

/// Builds a logical plan from a SELECT statement.
///
/// # Errors
///
/// Returns [`Error::Query`] when the select list is empty.
pub fn build_logical_select(table: &Table, stmt: &SelectStmt) -> Result<LogicalPlan> {
    if stmt.items.is_empty() {
        return Err(Error::Query(
            "SELECT list must project at least one column".to_owned(),
        ));
    }
    let mut plan = LogicalPlan::Scan {
        table: table.name.clone(),
    };
    if let Some(pred) = &stmt.where_clause {
        plan = LogicalPlan::Filter {
            input: Box::new(plan),
            predicate: pred.clone(),
        };
    }
    if !stmt.order_by.is_empty() {
        plan = LogicalPlan::Sort {
            input: Box::new(plan),
            keys: stmt.order_by.clone(),
        };
    }
    if stmt.limit.is_some() || stmt.offset.is_some() {
        plan = LogicalPlan::Limit {
            input: Box::new(plan),
            offset: stmt.offset.clone(),
            limit: stmt.limit.clone(),
        };
    }
    Ok(LogicalPlan::Project {
        input: Box::new(plan),
        items: stmt.items.clone(),
    })
}

impl LogicalPlan {
    /// Formats a readable logical tree for teaching/debug.
    #[must_use]
    pub fn explain(&self) -> String {
        explain_logical(self, 0)
    }
}

fn explain_logical(plan: &LogicalPlan, indent: usize) -> String {
    let pad = "  ".repeat(indent);
    match plan {
        LogicalPlan::Scan { table } => format!("{pad}LogicalScan table={table}\n"),
        LogicalPlan::Filter { input, .. } => {
            format!("{pad}LogicalFilter\n{}", explain_logical(input, indent + 1))
        }
        LogicalPlan::Sort { input, keys } => {
            format!(
                "{pad}LogicalSort keys={}\n{}",
                keys.len(),
                explain_logical(input, indent + 1)
            )
        }
        LogicalPlan::Limit { input, .. } => {
            format!("{pad}LogicalLimit\n{}", explain_logical(input, indent + 1))
        }
        LogicalPlan::Project { input, items } => format!(
            "{pad}LogicalProject items={}\n{}",
            items.len(),
            explain_logical(input, indent + 1)
        ),
    }
}
