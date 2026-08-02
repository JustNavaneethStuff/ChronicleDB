//! Rule-based physical choice: prefer index access for simple predicates.

use chronicle_catalog::{names_eq, Catalog, Table};
use chronicle_common::{PageId, Result, Value};
use chronicle_sql::{BinaryOp, Expr, Literal, UnaryOp};

use super::logical::LogicalPlan;
use super::physical::PhysicalPlan;

/// Converts a logical plan into a physical plan, choosing index access when safe.
///
/// Index pushdown applies only to single-table `Filter(Scan)`. Joins and aggregates
/// use sequential scans for their leaf inputs.
///
/// # Errors
///
/// Propagates constant-evaluation errors from predicates.
pub fn optimize(catalog: &Catalog, logical: &LogicalPlan) -> Result<PhysicalPlan> {
    optimize_node(catalog, logical)
}

fn optimize_node(catalog: &Catalog, logical: &LogicalPlan) -> Result<PhysicalPlan> {
    match logical {
        LogicalPlan::Scan { table: name, alias } => Ok(PhysicalPlan::SeqScan {
            table: name.clone(),
            alias: alias.clone(),
        }),
        LogicalPlan::Filter { input, predicate } => {
            if let LogicalPlan::Scan { table: name, alias } = input.as_ref() {
                if let Some(table) = catalog.table(name) {
                    let bind = alias.as_deref().unwrap_or(name.as_str());
                    if let Some(access) = choose_index_access(table, bind, predicate)? {
                        return Ok(PhysicalPlan::Filter {
                            input: Box::new(access_to_plan(name, alias.clone(), access)),
                            predicate: predicate.clone(),
                        });
                    }
                }
            }
            Ok(PhysicalPlan::Filter {
                input: Box::new(optimize_node(catalog, input)?),
                predicate: predicate.clone(),
            })
        }
        LogicalPlan::Sort { input, keys } => Ok(PhysicalPlan::Sort {
            input: Box::new(optimize_node(catalog, input)?),
            keys: keys.clone(),
        }),
        LogicalPlan::Limit {
            input,
            offset,
            limit,
        } => Ok(PhysicalPlan::Limit {
            input: Box::new(optimize_node(catalog, input)?),
            offset: offset.clone(),
            limit: limit.clone(),
        }),
        LogicalPlan::Project { input, items } => Ok(PhysicalPlan::Project {
            input: Box::new(optimize_node(catalog, input)?),
            items: items.clone(),
        }),
        LogicalPlan::NestedLoopJoin {
            left,
            right,
            join_type,
            on,
            left_bind,
            right_bind,
            left_table,
            right_table,
        } => Ok(PhysicalPlan::NestedLoopJoin {
            left: Box::new(optimize_node(catalog, left)?),
            right: Box::new(optimize_node(catalog, right)?),
            join_type: *join_type,
            on: on.clone(),
            left_bind: left_bind.clone(),
            right_bind: right_bind.clone(),
            left_table: left_table.clone(),
            right_table: right_table.clone(),
        }),
        LogicalPlan::Aggregate {
            input,
            group_by,
            output,
        } => Ok(PhysicalPlan::Aggregate {
            input: Box::new(optimize_node(catalog, input)?),
            group_by: group_by.clone(),
            output: output.clone(),
        }),
    }
}

struct IndexAccess {
    index: String,
    root: PageId,
    eq: Option<Value>,
    start: Option<Value>,
    end: Option<Value>,
}

fn access_to_plan(table: &str, alias: Option<String>, access: IndexAccess) -> PhysicalPlan {
    if let Some(key) = access.eq {
        PhysicalPlan::IndexLookup {
            table: table.to_owned(),
            alias,
            index: access.index,
            root: access.root,
            key,
        }
    } else {
        PhysicalPlan::IndexRange {
            table: table.to_owned(),
            alias,
            index: access.index,
            root: access.root,
            start: access.start,
            end: access.end,
        }
    }
}

fn choose_index_access(table: &Table, bind: &str, predicate: &Expr) -> Result<Option<IndexAccess>> {
    let mut eq: Option<(usize, Value)> = None;
    let mut lower: Option<(usize, Value)> = None;
    let mut upper: Option<(usize, Value)> = None;

    collect_comparisons(table, bind, predicate, &mut eq, &mut lower, &mut upper)?;

    if let Some((col, key)) = eq {
        if let Some(index) = table.indexes.iter().find(|idx| idx.column_index == col) {
            return Ok(Some(IndexAccess {
                index: index.name.clone(),
                root: index.root,
                eq: Some(key),
                start: None,
                end: None,
            }));
        }
    }

    let col = match (&lower, &upper) {
        (Some((c, _)), Some((d, _))) if c == d => Some(*c),
        (Some((c, _)), None) | (None, Some((c, _))) => Some(*c),
        _ => None,
    };
    let Some(col) = col else {
        return Ok(None);
    };
    let Some(index) = table.indexes.iter().find(|idx| idx.column_index == col) else {
        return Ok(None);
    };
    Ok(Some(IndexAccess {
        index: index.name.clone(),
        root: index.root,
        eq: None,
        start: lower.map(|(_, v)| v),
        end: upper.map(|(_, v)| v),
    }))
}

fn collect_comparisons(
    table: &Table,
    bind: &str,
    expr: &Expr,
    eq: &mut Option<(usize, Value)>,
    lower: &mut Option<(usize, Value)>,
    upper: &mut Option<(usize, Value)>,
) -> Result<()> {
    match expr {
        Expr::Binary {
            left,
            op: BinaryOp::And,
            right,
            ..
        } => {
            collect_comparisons(table, bind, left, eq, lower, upper)?;
            collect_comparisons(table, bind, right, eq, lower, upper)?;
        }
        Expr::Binary {
            left, op, right, ..
        } => {
            if let Some((col, value, kind)) = match_column_cmp(table, bind, left, *op, right) {
                match kind {
                    CmpKind::Eq => *eq = Some((col, value)),
                    CmpKind::Ge | CmpKind::Gt => *lower = Some((col, value)),
                    CmpKind::Le | CmpKind::Lt => *upper = Some((col, value)),
                }
            }
        }
        _ => {}
    }
    Ok(())
}

enum CmpKind {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

fn match_column_cmp(
    table: &Table,
    bind: &str,
    left: &Expr,
    op: BinaryOp,
    right: &Expr,
) -> Option<(usize, Value, CmpKind)> {
    let kind = match op {
        BinaryOp::Eq => CmpKind::Eq,
        BinaryOp::Gt => CmpKind::Gt,
        BinaryOp::GtEq => CmpKind::Ge,
        BinaryOp::Lt => CmpKind::Lt,
        BinaryOp::LtEq => CmpKind::Le,
        _ => return None,
    };

    if let (Some(col), Some(value)) = (column_index(table, bind, left), const_value(right)) {
        return Some((col, value, kind));
    }
    if let (Some(col), Some(value)) = (column_index(table, bind, right), const_value(left)) {
        let flipped = match kind {
            CmpKind::Eq => CmpKind::Eq,
            CmpKind::Gt => CmpKind::Lt,
            CmpKind::Ge => CmpKind::Le,
            CmpKind::Lt => CmpKind::Gt,
            CmpKind::Le => CmpKind::Ge,
        };
        return Some((col, value, flipped));
    }
    None
}

fn column_index(table: &Table, bind: &str, expr: &Expr) -> Option<usize> {
    match expr {
        Expr::Ident(ident) => table.column_index(&ident.name),
        Expr::Qualified {
            qualifier, name, ..
        } if names_eq(&qualifier.name, &table.name) || names_eq(&qualifier.name, bind) => {
            table.column_index(&name.name)
        }
        _ => None,
    }
}

fn const_value(expr: &Expr) -> Option<Value> {
    match expr {
        Expr::Literal(lit) => Some(literal_to_value(lit)),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr,
            ..
        } => {
            if let Expr::Literal(lit) = expr.as_ref() {
                Some(match literal_to_value(lit) {
                    Value::Integer(v) => Value::Integer(v.wrapping_neg()),
                    Value::Float(v) => Value::Float(-v),
                    other => other,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn literal_to_value(lit: &Literal) -> Value {
    match lit {
        Literal::Null { .. } => Value::Null,
        Literal::Boolean { value, .. } => Value::Boolean(*value),
        Literal::Integer { value, .. } => Value::Integer(*value),
        Literal::Float { value, .. } => Value::Float(*value),
        Literal::String { value, .. } => Value::Text(value.clone()),
    }
}
