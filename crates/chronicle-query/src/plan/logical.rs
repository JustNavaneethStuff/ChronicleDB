//! Logical query plans (relational algebra).

use chronicle_catalog::Catalog;
use chronicle_common::{Error, Result};
use chronicle_sql::{Expr, FromClause, JoinType, OrderBy, SelectItem, SelectStmt, TableRef};

/// Logical relational operators produced from SQL.
#[derive(Debug, Clone)]
pub enum LogicalPlan {
    /// Full table scan producing base rows.
    Scan {
        /// Catalog table name.
        table: String,
        /// Optional SQL alias used for qualification.
        alias: Option<String>,
    },
    /// Filter rows with a predicate.
    Filter {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// WHERE / residual predicate.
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
    /// Project output columns (non-aggregate SELECT lists).
    Project {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// SELECT list.
        items: Vec<SelectItem>,
    },
    /// Nested-loop inner join of two inputs.
    NestedLoopJoin {
        /// Left input.
        left: Box<LogicalPlan>,
        /// Right input.
        right: Box<LogicalPlan>,
        /// Join type (Phase 11: Inner only).
        join_type: JoinType,
        /// ON predicate.
        on: Expr,
        /// Left bind name (alias or table).
        left_bind: String,
        /// Right bind name (alias or table).
        right_bind: String,
        /// Left catalog table name.
        left_table: String,
        /// Right catalog table name.
        right_table: String,
    },
    /// Hash aggregate with optional GROUP BY.
    Aggregate {
        /// Child plan.
        input: Box<LogicalPlan>,
        /// GROUP BY expressions.
        group_by: Vec<Expr>,
        /// Output columns in SELECT order.
        output: Vec<AggOutput>,
    },
}

/// One aggregate invocation from the SELECT list.
#[derive(Debug, Clone)]
pub enum AggCall {
    /// `COUNT(*)`
    CountStar,
    /// `COUNT(expr)` — counts non-NULL results.
    Count(Expr),
    /// `SUM(expr)`
    Sum(Expr),
    /// `MIN(expr)`
    Min(Expr),
    /// `MAX(expr)`
    Max(Expr),
}

/// Column produced by an aggregate plan node.
#[derive(Debug, Clone)]
pub enum AggOutput {
    /// Grouping expression.
    Group {
        /// Expression (must match GROUP BY).
        expr: Expr,
        /// Optional AS alias.
        alias: Option<String>,
    },
    /// Aggregate call.
    Agg {
        /// Aggregate function.
        call: AggCall,
        /// Optional AS alias.
        alias: Option<String>,
    },
}

/// Builds a logical plan from a SELECT statement.
///
/// # Errors
///
/// Returns [`Error::Query`] / [`Error::Catalog`] for unsupported shapes or unknown tables.
pub fn build_logical_select(catalog: &Catalog, stmt: &SelectStmt) -> Result<LogicalPlan> {
    if stmt.items.is_empty() {
        return Err(Error::Query(
            "SELECT list must project at least one column".to_owned(),
        ));
    }
    validate_from(&stmt.from, catalog)?;

    let mut plan = build_from(&stmt.from);

    if let Some(pred) = &stmt.where_clause {
        validate_no_agg_in_expr(pred, "WHERE")?;
        plan = LogicalPlan::Filter {
            input: Box::new(plan),
            predicate: pred.clone(),
        };
    }

    let has_agg = select_has_aggregate(&stmt.items) || !stmt.group_by.is_empty();
    if has_agg {
        let output = build_aggregate_outputs(&stmt.items, &stmt.group_by)?;
        for g in &stmt.group_by {
            validate_no_agg_in_expr(g, "GROUP BY")?;
        }
        plan = LogicalPlan::Aggregate {
            input: Box::new(plan),
            group_by: stmt.group_by.clone(),
            output,
        };
    }

    if !stmt.order_by.is_empty() {
        for ob in &stmt.order_by {
            if has_agg {
                // After aggregation, ORDER BY may reference output Idents only.
                validate_order_by_after_agg(&ob.expr)?;
            } else {
                validate_no_agg_in_expr(&ob.expr, "ORDER BY")?;
            }
        }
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

    if !has_agg {
        plan = LogicalPlan::Project {
            input: Box::new(plan),
            items: stmt.items.clone(),
        };
    }

    Ok(plan)
}

/// Collects distinct catalog table names referenced by a logical plan (for locking).
#[must_use]
pub fn logical_table_names(plan: &LogicalPlan) -> Vec<String> {
    let mut out = Vec::new();
    collect_tables(plan, &mut out);
    out.sort();
    out.dedup();
    out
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
        LogicalPlan::Scan { table, alias } => match alias {
            Some(a) => format!("{pad}LogicalScan table={table} AS {a}\n"),
            None => format!("{pad}LogicalScan table={table}\n"),
        },
        LogicalPlan::Filter { input, .. } => {
            format!("{pad}LogicalFilter\n{}", explain_logical(input, indent + 1))
        }
        LogicalPlan::Sort { input, keys } => format!(
            "{pad}LogicalSort keys={}\n{}",
            keys.len(),
            explain_logical(input, indent + 1)
        ),
        LogicalPlan::Limit { input, .. } => {
            format!("{pad}LogicalLimit\n{}", explain_logical(input, indent + 1))
        }
        LogicalPlan::Project { input, items } => format!(
            "{pad}LogicalProject items={}\n{}",
            items.len(),
            explain_logical(input, indent + 1)
        ),
        LogicalPlan::NestedLoopJoin {
            left,
            right,
            left_table,
            right_table,
            ..
        } => format!(
            "{pad}LogicalJoin Inner {left_table} ⋈ {right_table}\n{}{}",
            explain_logical(left, indent + 1),
            explain_logical(right, indent + 1)
        ),
        LogicalPlan::Aggregate {
            input,
            group_by,
            output,
        } => format!(
            "{pad}LogicalAggregate group_by={} output={}\n{}",
            group_by.len(),
            output.len(),
            explain_logical(input, indent + 1)
        ),
    }
}

fn validate_from(from: &FromClause, catalog: &Catalog) -> Result<()> {
    if from.joins.len() > 1 {
        return Err(Error::Query(
            "at most one INNER JOIN is supported".to_owned(),
        ));
    }
    ensure_table(catalog, &from.base.name.name)?;
    for join in &from.joins {
        if join.join_type != JoinType::Inner {
            return Err(Error::Query("only INNER JOIN is supported".to_owned()));
        }
        ensure_table(catalog, &join.right.name.name)?;
        validate_no_agg_in_expr(&join.on, "JOIN ON")?;
    }
    Ok(())
}

fn ensure_table(catalog: &Catalog, name: &str) -> Result<()> {
    if catalog.table(name).is_none() {
        return Err(Error::Catalog(format!("table `{name}` does not exist")));
    }
    Ok(())
}

fn build_from(from: &FromClause) -> LogicalPlan {
    let mut plan = scan_of(&from.base);
    for join in &from.joins {
        let left_table = leftmost_table(&plan);
        let left_bind = leftmost_bind(&plan);
        let right_bind = join.right.bind_name().to_owned();
        plan = LogicalPlan::NestedLoopJoin {
            left: Box::new(plan),
            right: Box::new(scan_of(&join.right)),
            join_type: join.join_type,
            on: join.on.clone(),
            left_bind,
            right_bind,
            left_table,
            right_table: join.right.name.name.clone(),
        };
    }
    plan
}

fn scan_of(table: &TableRef) -> LogicalPlan {
    LogicalPlan::Scan {
        table: table.name.name.clone(),
        alias: table.alias.as_ref().map(|a| a.name.clone()),
    }
}

fn leftmost_table(plan: &LogicalPlan) -> String {
    match plan {
        LogicalPlan::Scan { table, .. } => table.clone(),
        LogicalPlan::Filter { input, .. }
        | LogicalPlan::Project { input, .. }
        | LogicalPlan::Sort { input, .. }
        | LogicalPlan::Limit { input, .. }
        | LogicalPlan::Aggregate { input, .. } => leftmost_table(input),
        LogicalPlan::NestedLoopJoin { left_table, .. } => left_table.clone(),
    }
}

fn leftmost_bind(plan: &LogicalPlan) -> String {
    match plan {
        LogicalPlan::Scan { table, alias } => alias.clone().unwrap_or_else(|| table.clone()),
        LogicalPlan::Filter { input, .. }
        | LogicalPlan::Project { input, .. }
        | LogicalPlan::Sort { input, .. }
        | LogicalPlan::Limit { input, .. }
        | LogicalPlan::Aggregate { input, .. } => leftmost_bind(input),
        LogicalPlan::NestedLoopJoin { left_bind, .. } => left_bind.clone(),
    }
}

fn select_has_aggregate(items: &[SelectItem]) -> bool {
    items.iter().any(|item| match item {
        SelectItem::Expr { expr, .. } => expr_has_aggregate(expr),
        SelectItem::Wildcard { .. } => false,
    })
}

fn expr_has_aggregate(expr: &Expr) -> bool {
    match expr {
        Expr::Call { .. } => true,
        Expr::Unary { expr, .. } | Expr::IsNull { expr, .. } => expr_has_aggregate(expr),
        Expr::Binary { left, right, .. } => expr_has_aggregate(left) || expr_has_aggregate(right),
        _ => false,
    }
}

fn validate_no_agg_in_expr(expr: &Expr, clause: &str) -> Result<()> {
    if expr_has_aggregate(expr) {
        return Err(Error::Query(format!(
            "aggregates are not allowed in {clause}"
        )));
    }
    Ok(())
}

fn validate_order_by_after_agg(expr: &Expr) -> Result<()> {
    match expr {
        Expr::Ident(_) | Expr::Qualified { .. } | Expr::Literal(_) => Ok(()),
        Expr::Call { .. } => Err(Error::Query(
            "ORDER BY aggregate expressions are not supported; use an alias".to_owned(),
        )),
        Expr::Unary { expr, .. } | Expr::IsNull { expr, .. } => validate_order_by_after_agg(expr),
        Expr::Binary { left, right, .. } => {
            validate_order_by_after_agg(left)?;
            validate_order_by_after_agg(right)
        }
    }
}

fn build_aggregate_outputs(items: &[SelectItem], group_by: &[Expr]) -> Result<Vec<AggOutput>> {
    let mut output = Vec::new();
    let mut saw_agg = false;
    for item in items {
        match item {
            SelectItem::Wildcard { .. } => {
                return Err(Error::Query(
                    "SELECT * is not supported with GROUP BY / aggregates".to_owned(),
                ));
            }
            SelectItem::Expr { expr, alias } => {
                let alias = alias.as_ref().map(|a| a.name.clone());
                if let Some(call) = try_parse_agg(expr)? {
                    saw_agg = true;
                    output.push(AggOutput::Agg { call, alias });
                } else {
                    if !group_by.iter().any(|g| exprs_equal(g, expr)) {
                        return Err(Error::Query(
                            "SELECT expression must appear in GROUP BY or be an aggregate"
                                .to_owned(),
                        ));
                    }
                    validate_no_agg_in_expr(expr, "SELECT")?;
                    output.push(AggOutput::Group {
                        expr: expr.clone(),
                        alias,
                    });
                }
            }
        }
    }
    if !saw_agg && group_by.is_empty() {
        return Err(Error::Query(
            "aggregate query requires GROUP BY or aggregate functions".to_owned(),
        ));
    }
    Ok(output)
}

fn try_parse_agg(expr: &Expr) -> Result<Option<AggCall>> {
    let Expr::Call {
        name, args, star, ..
    } = expr
    else {
        return Ok(None);
    };
    let n = name.name.to_ascii_lowercase();
    if *star {
        if n != "count" || !args.is_empty() {
            return Err(Error::Query("only COUNT(*) is supported with *".to_owned()));
        }
        return Ok(Some(AggCall::CountStar));
    }
    match n.as_str() {
        "count" => {
            if args.len() != 1 {
                return Err(Error::Query("COUNT expects one argument or *".to_owned()));
            }
            validate_no_agg_in_expr(&args[0], "aggregate argument")?;
            Ok(Some(AggCall::Count(args[0].clone())))
        }
        "sum" => {
            if args.len() != 1 {
                return Err(Error::Query("SUM expects one argument".to_owned()));
            }
            validate_no_agg_in_expr(&args[0], "aggregate argument")?;
            Ok(Some(AggCall::Sum(args[0].clone())))
        }
        "min" => {
            if args.len() != 1 {
                return Err(Error::Query("MIN expects one argument".to_owned()));
            }
            validate_no_agg_in_expr(&args[0], "aggregate argument")?;
            Ok(Some(AggCall::Min(args[0].clone())))
        }
        "max" => {
            if args.len() != 1 {
                return Err(Error::Query("MAX expects one argument".to_owned()));
            }
            validate_no_agg_in_expr(&args[0], "aggregate argument")?;
            Ok(Some(AggCall::Max(args[0].clone())))
        }
        "avg" => Err(Error::Query("AVG is not supported yet".to_owned())),
        _ => Err(Error::Query(format!("unknown function `{}`", name.name))),
    }
}

fn exprs_equal(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Ident(x), Expr::Ident(y)) => x.name.eq_ignore_ascii_case(&y.name),
        (
            Expr::Qualified {
                qualifier: q1,
                name: n1,
                ..
            },
            Expr::Qualified {
                qualifier: q2,
                name: n2,
                ..
            },
        ) => q1.name.eq_ignore_ascii_case(&q2.name) && n1.name.eq_ignore_ascii_case(&n2.name),
        _ => false,
    }
}

fn collect_tables(plan: &LogicalPlan, out: &mut Vec<String>) {
    match plan {
        LogicalPlan::Scan { table, .. } => out.push(table.clone()),
        LogicalPlan::Filter { input, .. }
        | LogicalPlan::Project { input, .. }
        | LogicalPlan::Sort { input, .. }
        | LogicalPlan::Limit { input, .. }
        | LogicalPlan::Aggregate { input, .. } => collect_tables(input, out),
        LogicalPlan::NestedLoopJoin { left, right, .. } => {
            collect_tables(left, out);
            collect_tables(right, out);
        }
    }
}
