//! Expression evaluation with NULL-aware three-valued logic.

use chronicle_catalog::{names_eq, Table};
use chronicle_common::{Error, Result, Value};
use chronicle_sql::{BinaryOp, Expr, Literal, UnaryOp};

/// Evaluates an expression against a table row.
///
/// # Errors
///
/// Returns [`Error::Query`] for unknown columns, type mismatches, or invalid operations.
pub fn eval_expr(expr: &Expr, table: &Table, row: &[Value]) -> Result<Value> {
    match expr {
        Expr::Literal(lit) => Ok(literal_value(lit)),
        Expr::Ident(ident) => resolve_column(table, row, &ident.name, None),
        Expr::Qualified {
            qualifier, name, ..
        } => resolve_column(table, row, &name.name, Some(&qualifier.name)),
        Expr::Unary { op, expr, .. } => {
            let value = eval_expr(expr, table, row)?;
            eval_unary(*op, value)
        }
        Expr::Binary {
            left, op, right, ..
        } => {
            let left_value = eval_expr(left, table, row)?;
            let right_value = eval_expr(right, table, row)?;
            eval_binary(*op, left_value, right_value)
        }
        Expr::IsNull { expr, negated, .. } => {
            let value = eval_expr(expr, table, row)?;
            let is_null = value.is_null();
            Ok(Value::Boolean(if *negated { !is_null } else { is_null }))
        }
    }
}

/// Evaluates an expression that must not reference row columns (e.g. LIMIT).
///
/// # Errors
///
/// Returns [`Error::Query`] when column references appear or evaluation fails.
pub fn eval_constant(expr: &Expr) -> Result<Value> {
    match expr {
        Expr::Literal(lit) => Ok(literal_value(lit)),
        Expr::Ident(ident) => Err(Error::Query(format!(
            "column reference `{}` is not allowed in a constant expression",
            ident.name
        ))),
        Expr::Qualified { name, .. } => Err(Error::Query(format!(
            "column reference `{}` is not allowed in a constant expression",
            name.name
        ))),
        Expr::Unary { op, expr, .. } => {
            let value = eval_constant(expr)?;
            eval_unary(*op, value)
        }
        Expr::Binary {
            left, op, right, ..
        } => {
            let left_value = eval_constant(left)?;
            let right_value = eval_constant(right)?;
            eval_binary(*op, left_value, right_value)
        }
        Expr::IsNull { expr, negated, .. } => {
            let value = eval_constant(expr)?;
            let is_null = value.is_null();
            Ok(Value::Boolean(if *negated { !is_null } else { is_null }))
        }
    }
}

/// Returns true when a WHERE predicate admits the row (only SQL TRUE passes).
///
/// # Errors
///
/// Propagates expression evaluation errors.
pub fn predicate_matches(expr: &Expr, table: &Table, row: &[Value]) -> Result<bool> {
    match eval_expr(expr, table, row)? {
        Value::Boolean(true) => Ok(true),
        Value::Boolean(false) | Value::Null => Ok(false),
        other => Err(Error::Query(format!(
            "WHERE clause must be boolean, found {other}"
        ))),
    }
}

fn literal_value(lit: &Literal) -> Value {
    match lit {
        Literal::Null { .. } => Value::Null,
        Literal::Integer { value, .. } => Value::Integer(*value),
        Literal::Float { value, .. } => Value::Float(*value),
        Literal::Boolean { value, .. } => Value::Boolean(*value),
        Literal::String { value, .. } => Value::Text(value.clone()),
    }
}

fn resolve_column(
    table: &Table,
    row: &[Value],
    column: &str,
    qualifier: Option<&str>,
) -> Result<Value> {
    if let Some(qualifier) = qualifier {
        if !names_eq(qualifier, &table.name) {
            return Err(Error::Query(format!(
                "unknown table qualifier `{qualifier}` (expected `{}`)",
                table.name
            )));
        }
    }
    let idx = table.column_index(column).ok_or_else(|| {
        Error::Query(format!(
            "column `{column}` not found in table `{}`",
            table.name
        ))
    })?;
    row.get(idx)
        .cloned()
        .ok_or_else(|| Error::Internal(format!("row missing column index {idx}")))
}

fn eval_unary(op: UnaryOp, value: Value) -> Result<Value> {
    match op {
        UnaryOp::Not => match value {
            Value::Boolean(v) => Ok(Value::Boolean(!v)),
            Value::Null => Ok(Value::Null),
            other => Err(Error::Query(format!(
                "NOT requires a boolean operand, found {other}"
            ))),
        },
        UnaryOp::Plus => match value {
            Value::Integer(_) | Value::Float(_) | Value::Null => Ok(value),
            other => Err(Error::Query(format!(
                "unary `+` requires a numeric operand, found {other}"
            ))),
        },
        UnaryOp::Minus => match value {
            Value::Integer(v) => {
                Ok(Value::Integer(v.checked_neg().ok_or_else(|| {
                    Error::Query("integer negation overflow".to_owned())
                })?))
            }
            Value::Float(v) => Ok(Value::Float(-v)),
            Value::Null => Ok(Value::Null),
            other => Err(Error::Query(format!(
                "unary `-` requires a numeric operand, found {other}"
            ))),
        },
    }
}

fn eval_binary(op: BinaryOp, left: Value, right: Value) -> Result<Value> {
    match op {
        BinaryOp::And => logic_and(left, right),
        BinaryOp::Or => logic_or(left, right),
        BinaryOp::Eq => cmp_eq(&left, &right),
        BinaryOp::NotEq => match cmp_eq(&left, &right)? {
            Value::Boolean(v) => Ok(Value::Boolean(!v)),
            Value::Null => Ok(Value::Null),
            other => Err(Error::Internal(format!(
                "equality produced non-boolean {other}"
            ))),
        },
        BinaryOp::Lt => cmp_ord(&left, &right, OrderingKind::Lt),
        BinaryOp::LtEq => cmp_ord(&left, &right, OrderingKind::LtEq),
        BinaryOp::Gt => cmp_ord(&left, &right, OrderingKind::Gt),
        BinaryOp::GtEq => cmp_ord(&left, &right, OrderingKind::GtEq),
        BinaryOp::Plus => arith(&left, &right, ArithOp::Add),
        BinaryOp::Minus => arith(&left, &right, ArithOp::Sub),
        BinaryOp::Multiply => arith(&left, &right, ArithOp::Mul),
        BinaryOp::Divide => arith(&left, &right, ArithOp::Div),
    }
}

fn as_bool(value: Value) -> Result<Option<bool>> {
    match value {
        Value::Boolean(v) => Ok(Some(v)),
        Value::Null => Ok(None),
        other => Err(Error::Query(format!(
            "logical operator requires boolean operands, found {other}"
        ))),
    }
}

fn logic_and(left: Value, right: Value) -> Result<Value> {
    let l = as_bool(left)?;
    let r = as_bool(right)?;
    Ok(match (l, r) {
        (Some(false), _) | (_, Some(false)) => Value::Boolean(false),
        (Some(true), Some(true)) => Value::Boolean(true),
        _ => Value::Null,
    })
}

fn logic_or(left: Value, right: Value) -> Result<Value> {
    let l = as_bool(left)?;
    let r = as_bool(right)?;
    Ok(match (l, r) {
        (Some(true), _) | (_, Some(true)) => Value::Boolean(true),
        (Some(false), Some(false)) => Value::Boolean(false),
        _ => Value::Null,
    })
}

fn cmp_eq(left: &Value, right: &Value) -> Result<Value> {
    if left.is_null() || right.is_null() {
        return Ok(Value::Null);
    }
    if left.data_type() != right.data_type() {
        return Err(Error::Query(format!(
            "cannot compare values of different types: {left} and {right}"
        )));
    }
    Ok(Value::Boolean(left == right))
}

#[derive(Clone, Copy)]
enum OrderingKind {
    Lt,
    LtEq,
    Gt,
    GtEq,
}

fn cmp_ord(left: &Value, right: &Value, kind: OrderingKind) -> Result<Value> {
    if left.is_null() || right.is_null() {
        return Ok(Value::Null);
    }
    let ordering = compare_values(left, right)?;
    let result = match kind {
        OrderingKind::Lt => ordering.is_lt(),
        OrderingKind::LtEq => ordering.is_le(),
        OrderingKind::Gt => ordering.is_gt(),
        OrderingKind::GtEq => ordering.is_ge(),
    };
    Ok(Value::Boolean(result))
}

/// Compares two non-null values of the same type for ordering.
///
/// # Errors
///
/// Returns [`Error::Query`] for incompatible types.
pub fn compare_values(left: &Value, right: &Value) -> Result<std::cmp::Ordering> {
    match (left, right) {
        (Value::Integer(a), Value::Integer(b)) => Ok(a.cmp(b)),
        (Value::Float(a), Value::Float(b)) => Ok(a.total_cmp(b)),
        (Value::Boolean(a), Value::Boolean(b)) => Ok(a.cmp(b)),
        (Value::Text(a), Value::Text(b)) => Ok(a.cmp(b)),
        (Value::Null, _) | (_, Value::Null) => Err(Error::Internal(
            "compare_values called with NULL".to_owned(),
        )),
        _ => Err(Error::Query(format!(
            "cannot order values of different types: {left} and {right}"
        ))),
    }
}

#[derive(Clone, Copy)]
enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
}

fn arith(left: &Value, right: &Value, op: ArithOp) -> Result<Value> {
    if left.is_null() || right.is_null() {
        return Ok(Value::Null);
    }
    match (left, right) {
        (Value::Integer(a), Value::Integer(b)) => {
            let value = match op {
                ArithOp::Add => a.checked_add(*b),
                ArithOp::Sub => a.checked_sub(*b),
                ArithOp::Mul => a.checked_mul(*b),
                ArithOp::Div => {
                    if *b == 0 {
                        return Err(Error::Query("division by zero".to_owned()));
                    }
                    a.checked_div(*b)
                }
            }
            .ok_or_else(|| Error::Query("integer arithmetic overflow".to_owned()))?;
            Ok(Value::Integer(value))
        }
        (Value::Float(a), Value::Float(b)) => {
            let value = match op {
                ArithOp::Add => a + b,
                ArithOp::Sub => a - b,
                ArithOp::Mul => a * b,
                ArithOp::Div => {
                    if *b == 0.0 {
                        return Err(Error::Query("division by zero".to_owned()));
                    }
                    a / b
                }
            };
            Ok(Value::Float(value))
        }
        _ => Err(Error::Query(format!(
            "arithmetic requires matching numeric types, found {left} and {right}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use chronicle_catalog::{Catalog, Column};
    use chronicle_common::DataType;
    use chronicle_sql::{parse_one, Statement};

    use super::*;

    fn sample_table() -> chronicle_catalog::Table {
        let mut catalog = Catalog::new();
        let cols = vec![
            Column::new(
                catalog.alloc_column_id(),
                "id",
                DataType::Integer,
                true,
                true,
            ),
            Column::new(
                catalog.alloc_column_id(),
                "active",
                DataType::Boolean,
                true,
                false,
            ),
        ];
        catalog.create_table("t", cols).unwrap();
        catalog.table("t").unwrap().clone()
    }

    #[test]
    fn where_three_valued_logic() {
        let table = sample_table();
        let row = vec![Value::Integer(1), Value::Boolean(true)];
        let Statement::Select(select) =
            parse_one("SELECT id FROM t WHERE active = true AND id = 1").unwrap()
        else {
            panic!("select");
        };
        let pred = select.where_clause.as_ref().unwrap();
        assert!(predicate_matches(pred, &table, &row).unwrap());
    }

    #[test]
    fn null_equality_is_unknown() {
        let table = sample_table();
        let row = vec![Value::Integer(1), Value::Boolean(true)];
        let Statement::Select(select) = parse_one("SELECT id FROM t WHERE id = NULL").unwrap()
        else {
            panic!("select");
        };
        assert!(!predicate_matches(select.where_clause.as_ref().unwrap(), &table, &row).unwrap());
    }
}
