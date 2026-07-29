//! SQL execution against the persistent catalog and heap pages.

use chronicle_catalog::{
    delete_record, insert_row, save_catalog, scan_table, update_row, Catalog, Column, Table,
    TableIndex,
};
use chronicle_common::{DataType, Error, Result, Value};
use chronicle_index::create_empty_index;
use chronicle_sql::{
    ColumnDef, CreateIndexStmt, CreateTableStmt, DeleteStmt, Expr, InsertStmt, OrderDirection,
    SelectItem, SelectStmt, Statement, TypeName, UpdateStmt,
};
use chronicle_storage::BufferPool;

use crate::eval::{compare_values, eval_constant, eval_expr, predicate_matches};

/// Result of executing one or more statements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecResult {
    /// Non-row-producing statement(s).
    Done {
        /// Rows inserted, updated, or deleted.
        rows_affected: u64,
    },
    /// Row-producing SELECT.
    Rows {
        /// Output column names.
        columns: Vec<String>,
        /// Result rows.
        rows: Vec<Vec<Value>>,
    },
}

/// Executes a single statement against the catalog and heap store.
///
/// # Errors
///
/// Returns catalog, constraint, query, or storage errors.
pub fn execute_statement(
    pool: &mut BufferPool,
    catalog: &mut Catalog,
    statement: &Statement,
) -> Result<ExecResult> {
    match statement {
        Statement::CreateTable(stmt) => {
            execute_create_table(pool, catalog, stmt)?;
            Ok(ExecResult::Done { rows_affected: 0 })
        }
        Statement::CreateIndex(stmt) => {
            execute_create_index(pool, catalog, stmt)?;
            Ok(ExecResult::Done { rows_affected: 0 })
        }
        Statement::Insert(stmt) => {
            let n = execute_insert(pool, catalog, stmt)?;
            Ok(ExecResult::Done { rows_affected: n })
        }
        Statement::Select(stmt) => execute_select(pool, catalog, stmt),
        Statement::Update(stmt) => {
            let n = execute_update(pool, catalog, stmt)?;
            Ok(ExecResult::Done { rows_affected: n })
        }
        Statement::Delete(stmt) => {
            let n = execute_delete(pool, catalog, stmt)?;
            Ok(ExecResult::Done { rows_affected: n })
        }
    }
}

fn execute_create_table(
    pool: &mut BufferPool,
    catalog: &mut Catalog,
    stmt: &CreateTableStmt,
) -> Result<()> {
    let mut columns = Vec::with_capacity(stmt.columns.len());
    for def in &stmt.columns {
        columns.push(column_from_def(catalog, def));
    }
    let table_name = stmt.name.name.clone();
    catalog.create_table(table_name.clone(), columns)?;

    // Auto-create a unique B+ tree for PRIMARY KEY columns.
    let pk = catalog.table(&table_name).and_then(|t| t.primary_key);
    if let Some(pk_idx) = pk {
        let root = create_empty_index(pool)?;
        let index = TableIndex {
            id: catalog.alloc_index_id(),
            name: format!("{table_name}_pkey"),
            column_index: pk_idx,
            unique: true,
            root,
        };
        catalog.add_index(&table_name, index)?;
    }

    save_catalog(pool, catalog)?;
    pool.sync()?;
    Ok(())
}

fn execute_create_index(
    pool: &mut BufferPool,
    catalog: &mut Catalog,
    stmt: &CreateIndexStmt,
) -> Result<()> {
    let table_name = stmt.table.name.clone();
    let column_index = {
        let table = catalog
            .table(&table_name)
            .ok_or_else(|| Error::Catalog(format!("table `{table_name}` does not exist")))?;
        table.column_index(&stmt.column.name).ok_or_else(|| {
            Error::Catalog(format!(
                "column `{}` not found in table `{table_name}`",
                stmt.column.name
            ))
        })?
    };

    // Reject duplicate index names across the whole catalog.
    for table in catalog.tables_slice() {
        if table
            .indexes
            .iter()
            .any(|idx| chronicle_catalog::names_eq(&idx.name, &stmt.name.name))
        {
            return Err(Error::Catalog(format!(
                "index `{}` already exists",
                stmt.name.name
            )));
        }
    }

    let mut root = create_empty_index(pool)?;
    // Backfill from existing rows.
    {
        let table = catalog.table(&table_name).expect("checked");
        let rows = scan_table(pool, table)?;
        let unique = stmt.unique;
        for (rid, row) in rows {
            let key = &row[column_index];
            if key.is_null() {
                if unique {
                    return Err(Error::Constraint(format!(
                        "NULL value in unique index `{}`",
                        stmt.name.name
                    )));
                }
                continue;
            }
            root = chronicle_index::insert_key(pool, root, unique, key, rid)?;
        }
    }

    let index = TableIndex {
        id: catalog.alloc_index_id(),
        name: stmt.name.name.clone(),
        column_index,
        unique: stmt.unique,
        root,
    };
    catalog.add_index(&table_name, index)?;
    save_catalog(pool, catalog)?;
    pool.sync()?;
    Ok(())
}

fn column_from_def(catalog: &mut Catalog, def: &ColumnDef) -> Column {
    Column::new(
        catalog.alloc_column_id(),
        def.name.name.clone(),
        type_name_to_data_type(def.data_type),
        def.not_null || def.primary_key,
        def.primary_key,
    )
}

const fn type_name_to_data_type(ty: TypeName) -> DataType {
    match ty {
        TypeName::Integer => DataType::Integer,
        TypeName::Float => DataType::Float,
        TypeName::Boolean => DataType::Boolean,
        TypeName::Text => DataType::Text,
    }
}

fn execute_insert(pool: &mut BufferPool, catalog: &mut Catalog, stmt: &InsertStmt) -> Result<u64> {
    let table_name = stmt.table.name.clone();
    if catalog.table(&table_name).is_none() {
        return Err(Error::Catalog(format!(
            "table `{table_name}` does not exist"
        )));
    }

    let column_map = {
        let table = catalog.table(&table_name).expect("checked above");
        resolve_insert_columns(table, stmt)?
    };

    let mut inserted = 0_u64;
    let mut pages_changed = false;
    for value_exprs in &stmt.rows {
        if value_exprs.len() != column_map.len() {
            return Err(Error::Query(format!(
                "INSERT expected {} value(s), found {}",
                column_map.len(),
                value_exprs.len()
            )));
        }

        let mut row = {
            let table = catalog.table(&table_name).expect("checked above");
            vec![Value::Null; table.columns.len()]
        };

        for (value_expr, &col_idx) in value_exprs.iter().zip(&column_map) {
            let value = eval_constant(value_expr)?;
            let table = catalog.table(&table_name).expect("checked above");
            validate_insert_value(table, col_idx, &value)?;
            row[col_idx] = value;
        }

        {
            let table = catalog.table(&table_name).expect("checked above");
            for (idx, column) in table.columns.iter().enumerate() {
                if column.not_null && row[idx].is_null() {
                    return Err(Error::Constraint(format!(
                        "NULL value in NOT NULL column `{}.{}`",
                        table.name, column.name
                    )));
                }
            }
        }

        let before = catalog
            .table(&table_name)
            .expect("checked above")
            .heap_pages
            .len();
        let table = catalog.table_mut(&table_name).expect("checked above");
        insert_row(pool, table, &row)?;
        if table.heap_pages.len() != before || !table.indexes.is_empty() {
            pages_changed = true;
        }
        inserted = inserted.saturating_add(1);
    }

    if pages_changed {
        save_catalog(pool, catalog)?;
    }
    pool.sync()?;
    Ok(inserted)
}

fn resolve_insert_columns(table: &Table, stmt: &InsertStmt) -> Result<Vec<usize>> {
    if let Some(names) = &stmt.columns {
        let mut indices = Vec::with_capacity(names.len());
        for ident in names {
            let idx = table.column_index(&ident.name).ok_or_else(|| {
                Error::Catalog(format!(
                    "column `{}` not found in table `{}`",
                    ident.name, table.name
                ))
            })?;
            if indices.contains(&idx) {
                return Err(Error::Query(format!(
                    "column `{}` specified more than once in INSERT",
                    ident.name
                )));
            }
            indices.push(idx);
        }
        Ok(indices)
    } else {
        Ok((0..table.columns.len()).collect())
    }
}

fn validate_insert_value(table: &Table, col_idx: usize, value: &Value) -> Result<()> {
    let column = &table.columns[col_idx];
    if !value.is_compatible_with(column.data_type) {
        return Err(Error::Constraint(format!(
            "value {value} is not compatible with column `{}.{}` ({})",
            table.name, column.name, column.data_type
        )));
    }
    Ok(())
}

fn execute_select(
    pool: &mut BufferPool,
    catalog: &Catalog,
    stmt: &SelectStmt,
) -> Result<ExecResult> {
    let table = catalog
        .table(&stmt.from.name)
        .ok_or_else(|| Error::Catalog(format!("table `{}` does not exist", stmt.from.name)))?;

    let scanned = scan_table(pool, table)?;
    let mut matched: Vec<(usize, Vec<Value>)> = Vec::new();
    for (idx, (_rid, row)) in scanned.into_iter().enumerate() {
        if let Some(pred) = &stmt.where_clause {
            if !predicate_matches(pred, table, &row)? {
                continue;
            }
        }
        matched.push((idx, row));
    }

    if !stmt.order_by.is_empty() {
        let mut keyed: Vec<(Vec<Value>, Vec<Value>)> = Vec::with_capacity(matched.len());
        for (_, row) in matched {
            let mut keys = Vec::with_capacity(stmt.order_by.len());
            for order in &stmt.order_by {
                keys.push(eval_expr(&order.expr, table, &row)?);
            }
            keyed.push((keys, row));
        }
        keyed.sort_by(|(left_keys, _), (right_keys, _)| {
            for (order, (left_key, right_key)) in stmt
                .order_by
                .iter()
                .zip(left_keys.iter().zip(right_keys.iter()))
            {
                let cmp = compare_sort_keys(left_key, right_key, order.direction);
                if cmp != std::cmp::Ordering::Equal {
                    return cmp;
                }
            }
            std::cmp::Ordering::Equal
        });
        matched = keyed
            .into_iter()
            .enumerate()
            .map(|(idx, (_, row))| (idx, row))
            .collect();
    }

    let offset = eval_limit_offset(stmt.offset.as_ref(), 0)?;
    let limit = match &stmt.limit {
        Some(expr) => Some(eval_limit_offset(Some(expr), 0)?),
        None => None,
    };

    let sliced = matched.into_iter().skip(offset);
    let sliced: Vec<Vec<Value>> = if let Some(limit) = limit {
        sliced.take(limit).map(|(_, row)| row).collect()
    } else {
        sliced.map(|(_, row)| row).collect()
    };

    let (columns, projectors) = plan_projection(table, &stmt.items)?;
    let mut rows = Vec::with_capacity(sliced.len());
    for row in sliced {
        let mut out = Vec::with_capacity(projectors.len());
        for projector in &projectors {
            out.push(projector.eval(table, &row)?);
        }
        rows.push(out);
    }

    Ok(ExecResult::Rows { columns, rows })
}

fn execute_update(pool: &mut BufferPool, catalog: &mut Catalog, stmt: &UpdateStmt) -> Result<u64> {
    let table_name = stmt.table.name.clone();
    if catalog.table(&table_name).is_none() {
        return Err(Error::Catalog(format!(
            "table `{table_name}` does not exist"
        )));
    }

    let assignments: Vec<(usize, &Expr)> = {
        let table = catalog.table(&table_name).expect("checked");
        let mut out = Vec::new();
        for assignment in &stmt.assignments {
            let idx = table.column_index(&assignment.column.name).ok_or_else(|| {
                Error::Catalog(format!(
                    "column `{}` not found in table `{}`",
                    assignment.column.name, table.name
                ))
            })?;
            out.push((idx, &assignment.value));
        }
        out
    };

    let targets = {
        let table = catalog.table(&table_name).expect("checked");
        let scanned = scan_table(pool, table)?;
        let mut matched = Vec::new();
        for (rid, row) in scanned {
            if let Some(pred) = &stmt.where_clause {
                if !predicate_matches(pred, table, &row)? {
                    continue;
                }
            }
            matched.push((rid, row));
        }
        matched
    };

    let mut updated = 0_u64;
    let mut pages_changed = false;
    for (rid, mut row) in targets {
        let old_row = row.clone();
        {
            let table = catalog.table(&table_name).expect("checked");
            for &(idx, expr) in &assignments {
                let value = eval_expr(expr, table, &row)?;
                validate_insert_value(table, idx, &value)?;
                row[idx] = value;
            }
            for (idx, column) in table.columns.iter().enumerate() {
                if column.not_null && row[idx].is_null() {
                    return Err(Error::Constraint(format!(
                        "NULL value in NOT NULL column `{}.{}`",
                        table.name, column.name
                    )));
                }
            }
        }

        let before = catalog
            .table(&table_name)
            .expect("checked")
            .heap_pages
            .len();
        let table = catalog.table_mut(&table_name).expect("checked");
        update_row(pool, table, rid, &old_row, &row)?;
        if table.heap_pages.len() != before || !table.indexes.is_empty() {
            pages_changed = true;
        }
        updated = updated.saturating_add(1);
    }

    if pages_changed {
        save_catalog(pool, catalog)?;
    }
    pool.sync()?;
    Ok(updated)
}

fn execute_delete(pool: &mut BufferPool, catalog: &mut Catalog, stmt: &DeleteStmt) -> Result<u64> {
    let table_name = stmt.table.name.clone();
    let table = catalog
        .table(&table_name)
        .ok_or_else(|| Error::Catalog(format!("table `{table_name}` does not exist")))?;

    let scanned = scan_table(pool, table)?;
    let mut targets = Vec::new();
    for (rid, row) in scanned {
        if let Some(pred) = &stmt.where_clause {
            if !predicate_matches(pred, table, &row)? {
                continue;
            }
        }
        targets.push((rid, row));
    }

    let has_indexes = !catalog
        .table(&table_name)
        .expect("checked")
        .indexes
        .is_empty();
    for (rid, row) in &targets {
        let table = catalog.table_mut(&table_name).expect("checked");
        delete_record(pool, table, *rid, row)?;
    }
    if has_indexes {
        save_catalog(pool, catalog)?;
    }
    pool.sync()?;
    Ok(u64::try_from(targets.len()).unwrap_or(u64::MAX))
}

fn compare_sort_keys(left: &Value, right: &Value, direction: OrderDirection) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let cmp = match (left.is_null(), right.is_null()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => compare_values(left, right).unwrap_or(Ordering::Equal),
    };
    match direction {
        OrderDirection::Asc => cmp,
        OrderDirection::Desc => cmp.reverse(),
    }
}

fn eval_limit_offset(expr: Option<&Expr>, default: usize) -> Result<usize> {
    let Some(expr) = expr else {
        return Ok(default);
    };
    match eval_constant(expr)? {
        Value::Integer(v) if v >= 0 => usize::try_from(v)
            .map_err(|_| Error::Query(format!("LIMIT/OFFSET value {v} is too large"))),
        Value::Integer(v) => Err(Error::Query(format!(
            "LIMIT/OFFSET must be non-negative, found {v}"
        ))),
        other => Err(Error::Query(format!(
            "LIMIT/OFFSET must be an integer, found {other}"
        ))),
    }
}

enum Projector {
    Column(usize),
    Expr(Expr),
}

impl Projector {
    fn eval(&self, table: &Table, row: &[Value]) -> Result<Value> {
        match self {
            Self::Column(idx) => row
                .get(*idx)
                .cloned()
                .ok_or_else(|| Error::Internal(format!("missing column {idx}"))),
            Self::Expr(expr) => eval_expr(expr, table, row),
        }
    }
}

fn plan_projection(table: &Table, items: &[SelectItem]) -> Result<(Vec<String>, Vec<Projector>)> {
    let mut columns = Vec::new();
    let mut projectors = Vec::new();

    for item in items {
        match item {
            SelectItem::Wildcard { .. } => {
                for (idx, column) in table.columns.iter().enumerate() {
                    columns.push(column.name.clone());
                    projectors.push(Projector::Column(idx));
                }
            }
            SelectItem::Expr { expr, alias } => {
                let name = alias
                    .as_ref()
                    .map_or_else(|| default_select_name(expr), |a| a.name.clone());
                columns.push(name);
                if let Expr::Ident(ident) = expr {
                    if let Some(idx) = table.column_index(&ident.name) {
                        projectors.push(Projector::Column(idx));
                        continue;
                    }
                }
                projectors.push(Projector::Expr(expr.clone()));
            }
        }
    }

    if columns.is_empty() {
        return Err(Error::Query(
            "SELECT list must project at least one column".to_owned(),
        ));
    }

    Ok((columns, projectors))
}

fn default_select_name(expr: &Expr) -> String {
    match expr {
        Expr::Ident(ident) => ident.name.clone(),
        Expr::Qualified {
            qualifier, name, ..
        } => format!("{}.{}", qualifier.name, name.name),
        _ => "?column?".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use chronicle_sql::parse;
    use chronicle_storage::{BufferPool, FileManager};
    use tempfile::TempDir;

    use super::*;

    fn open_pool(path: &std::path::Path, page_size: usize) -> BufferPool {
        let file = if path.exists() {
            FileManager::open(path).unwrap()
        } else {
            FileManager::create(path, page_size).unwrap()
        };
        BufferPool::new(file, 8).unwrap()
    }

    fn open_temp() -> (TempDir, BufferPool, Catalog) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("phase5.cdb");
        let pool = open_pool(&path, 256);
        (dir, pool, Catalog::new())
    }

    #[test]
    fn end_to_end_persist_and_reopen() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("e2e.cdb");
        {
            let mut pool = open_pool(&path, 512);
            let mut catalog = Catalog::new();
            for sql in [
                "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, active BOOLEAN NOT NULL);",
                "INSERT INTO users VALUES (1, 'Asha', true), (2, 'Bea', false);",
                "UPDATE users SET active = false WHERE id = 1;",
            ] {
                let script = parse(sql).unwrap();
                execute_statement(&mut pool, &mut catalog, &script.statements[0]).unwrap();
            }
        }

        let mut pool = open_pool(&path, 512);
        let catalog = chronicle_catalog::load_catalog(&mut pool).unwrap();
        let script = parse("SELECT name FROM users WHERE active = false ORDER BY name;").unwrap();
        let mut catalog = catalog;
        let result = execute_statement(&mut pool, &mut catalog, &script.statements[0]).unwrap();
        let ExecResult::Rows { columns, rows } = result else {
            panic!("rows");
        };
        assert_eq!(columns, vec!["name".to_owned()]);
        assert_eq!(
            rows,
            vec![
                vec![Value::Text("Asha".into())],
                vec![Value::Text("Bea".into())],
            ]
        );
    }

    #[test]
    fn delete_rows() {
        let (_dir, mut pool, mut catalog) = open_temp();
        for sql in [
            "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);",
            "INSERT INTO t VALUES (1, 'a'), (2, 'b');",
            "DELETE FROM t WHERE id = 1;",
        ] {
            let script = parse(sql).unwrap();
            execute_statement(&mut pool, &mut catalog, &script.statements[0]).unwrap();
        }
        let script = parse("SELECT id FROM t;").unwrap();
        let ExecResult::Rows { rows, .. } =
            execute_statement(&mut pool, &mut catalog, &script.statements[0]).unwrap()
        else {
            panic!("rows");
        };
        assert_eq!(rows, vec![vec![Value::Integer(2)]]);
    }
}
