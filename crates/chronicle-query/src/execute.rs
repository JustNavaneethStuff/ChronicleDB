//! Volcano-style execution of physical plans.

use chronicle_catalog::{fetch_row, scan_table, Catalog, Table};
use chronicle_common::{Error, Result, Value};
use chronicle_index::{lookup_key, range_scan};
use chronicle_sql::{Expr, OrderBy, OrderDirection, SelectItem};
use chronicle_storage::BufferPool;

use crate::eval::{compare_values, eval_constant, eval_expr, predicate_matches};
use crate::plan::PhysicalPlan;

/// Runs a physical plan to completion and returns projected rows.
///
/// # Errors
///
/// Returns catalog, query, or storage errors.
pub fn execute_plan(
    pool: &mut BufferPool,
    catalog: &Catalog,
    plan: &PhysicalPlan,
) -> Result<(Vec<String>, Vec<Vec<Value>>)> {
    let mut iter = build_iterator(pool, catalog, plan)?;
    let columns = iter.columns().to_vec();
    let mut rows = Vec::new();
    while let Some(row) = iter.next_tuple(pool, catalog)? {
        rows.push(row);
    }
    Ok((columns, rows))
}

trait TupleIter {
    fn columns(&self) -> &[String];
    fn next_tuple(
        &mut self,
        pool: &mut BufferPool,
        catalog: &Catalog,
    ) -> Result<Option<Vec<Value>>>;
}

enum PlanIter {
    SeqScan(SeqScanIter),
    IndexLookup(IndexLookupIter),
    IndexRange(IndexRangeIter),
    Filter(FilterIter),
    Sort(SortIter),
    Limit(LimitIter),
    Project(ProjectIter),
}

impl TupleIter for PlanIter {
    fn columns(&self) -> &[String] {
        match self {
            Self::SeqScan(i) => i.columns(),
            Self::IndexLookup(i) => i.columns(),
            Self::IndexRange(i) => i.columns(),
            Self::Filter(i) => i.columns(),
            Self::Sort(i) => i.columns(),
            Self::Limit(i) => i.columns(),
            Self::Project(i) => i.columns(),
        }
    }

    fn next_tuple(
        &mut self,
        pool: &mut BufferPool,
        catalog: &Catalog,
    ) -> Result<Option<Vec<Value>>> {
        match self {
            Self::SeqScan(i) => i.next_tuple(pool, catalog),
            Self::IndexLookup(i) => i.next_tuple(pool, catalog),
            Self::IndexRange(i) => i.next_tuple(pool, catalog),
            Self::Filter(i) => i.next_tuple(pool, catalog),
            Self::Sort(i) => i.next_tuple(pool, catalog),
            Self::Limit(i) => i.next_tuple(pool, catalog),
            Self::Project(i) => i.next_tuple(pool, catalog),
        }
    }
}

#[allow(clippy::too_many_lines)]
fn build_iterator(
    pool: &mut BufferPool,
    catalog: &Catalog,
    plan: &PhysicalPlan,
) -> Result<PlanIter> {
    match plan {
        PhysicalPlan::SeqScan { table } => {
            let table_meta = catalog
                .table(table)
                .ok_or_else(|| Error::Catalog(format!("table `{table}` does not exist")))?;
            let rows = scan_table(pool, table_meta)?
                .into_iter()
                .map(|(_, row)| row)
                .collect();
            Ok(PlanIter::SeqScan(SeqScanIter {
                columns: base_columns(table_meta),
                rows,
                pos: 0,
            }))
        }
        PhysicalPlan::IndexLookup {
            table, root, key, ..
        } => {
            let table_meta = catalog
                .table(table)
                .ok_or_else(|| Error::Catalog(format!("table `{table}` does not exist")))?;
            let mut rows = Vec::new();
            if let Some(rid) = lookup_key(pool, *root, key)? {
                rows.push(fetch_row(pool, rid)?);
            }
            Ok(PlanIter::IndexLookup(IndexLookupIter {
                columns: base_columns(table_meta),
                rows,
                pos: 0,
            }))
        }
        PhysicalPlan::IndexRange {
            table,
            root,
            start,
            end,
            ..
        } => {
            let table_meta = catalog
                .table(table)
                .ok_or_else(|| Error::Catalog(format!("table `{table}` does not exist")))?;
            let scanned = range_scan(pool, *root, start.as_ref(), end.as_ref())?;
            let mut rows = Vec::with_capacity(scanned.len());
            let mut seen = Vec::new();
            for (_, rid) in scanned {
                if seen.contains(&rid) {
                    continue;
                }
                seen.push(rid);
                rows.push(fetch_row(pool, rid)?);
            }
            Ok(PlanIter::IndexRange(IndexRangeIter {
                columns: base_columns(table_meta),
                rows,
                pos: 0,
            }))
        }
        PhysicalPlan::Filter { input, predicate } => {
            let input = Box::new(build_iterator(pool, catalog, input)?);
            Ok(PlanIter::Filter(FilterIter {
                columns: input.columns().to_vec(),
                input,
                predicate: predicate.clone(),
                table: leaf_table_name(plan).unwrap_or_default(),
            }))
        }
        PhysicalPlan::Sort { input, keys } => {
            let mut child = build_iterator(pool, catalog, input)?;
            let columns = child.columns().to_vec();
            let table_name = leaf_table_name(plan).unwrap_or_default();
            let table = catalog
                .table(&table_name)
                .ok_or_else(|| Error::Catalog(format!("table `{table_name}` does not exist")))?;
            let mut rows = Vec::new();
            while let Some(row) = child.next_tuple(pool, catalog)? {
                rows.push(row);
            }
            sort_rows(table, &mut rows, keys)?;
            Ok(PlanIter::Sort(SortIter {
                columns,
                rows,
                pos: 0,
            }))
        }
        PhysicalPlan::Limit {
            input,
            offset,
            limit,
        } => {
            let mut child = build_iterator(pool, catalog, input)?;
            let columns = child.columns().to_vec();
            let mut rows = Vec::new();
            while let Some(row) = child.next_tuple(pool, catalog)? {
                rows.push(row);
            }
            let off = eval_limit_offset(offset.as_ref(), 0)?;
            let lim = match limit {
                Some(expr) => Some(eval_limit_offset(Some(expr), 0)?),
                None => None,
            };
            let sliced: Vec<_> = if let Some(lim) = lim {
                rows.into_iter().skip(off).take(lim).collect()
            } else {
                rows.into_iter().skip(off).collect()
            };
            Ok(PlanIter::Limit(LimitIter {
                columns,
                rows: sliced,
                pos: 0,
            }))
        }
        PhysicalPlan::Project { input, items } => {
            let mut child = build_iterator(pool, catalog, input)?;
            let table_name = leaf_table_name(plan).unwrap_or_default();
            let table = catalog
                .table(&table_name)
                .ok_or_else(|| Error::Catalog(format!("table `{table_name}` does not exist")))?;
            let (columns, projectors) = plan_projection(table, items)?;
            let mut rows = Vec::new();
            while let Some(row) = child.next_tuple(pool, catalog)? {
                let mut out = Vec::with_capacity(projectors.len());
                for projector in &projectors {
                    out.push(projector.eval(table, &row)?);
                }
                rows.push(out);
            }
            Ok(PlanIter::Project(ProjectIter {
                columns,
                rows,
                pos: 0,
            }))
        }
    }
}

fn leaf_table_name(plan: &PhysicalPlan) -> Option<String> {
    match plan {
        PhysicalPlan::SeqScan { table }
        | PhysicalPlan::IndexLookup { table, .. }
        | PhysicalPlan::IndexRange { table, .. } => Some(table.clone()),
        PhysicalPlan::Filter { input, .. }
        | PhysicalPlan::Sort { input, .. }
        | PhysicalPlan::Limit { input, .. }
        | PhysicalPlan::Project { input, .. } => leaf_table_name(input),
    }
}

fn base_columns(table: &Table) -> Vec<String> {
    table.columns.iter().map(|c| c.name.clone()).collect()
}

struct SeqScanIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct IndexLookupIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct IndexRangeIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct FilterIter {
    columns: Vec<String>,
    input: Box<PlanIter>,
    predicate: Expr,
    table: String,
}
struct SortIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct LimitIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct ProjectIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}

macro_rules! impl_vec_iter {
    ($ty:ty) => {
        impl TupleIter for $ty {
            fn columns(&self) -> &[String] {
                &self.columns
            }
            fn next_tuple(
                &mut self,
                _pool: &mut BufferPool,
                _catalog: &Catalog,
            ) -> Result<Option<Vec<Value>>> {
                if self.pos >= self.rows.len() {
                    return Ok(None);
                }
                let row = self.rows[self.pos].clone();
                self.pos += 1;
                Ok(Some(row))
            }
        }
    };
}

impl_vec_iter!(SeqScanIter);
impl_vec_iter!(IndexLookupIter);
impl_vec_iter!(IndexRangeIter);
impl_vec_iter!(SortIter);
impl_vec_iter!(LimitIter);
impl_vec_iter!(ProjectIter);

impl TupleIter for FilterIter {
    fn columns(&self) -> &[String] {
        &self.columns
    }

    fn next_tuple(
        &mut self,
        pool: &mut BufferPool,
        catalog: &Catalog,
    ) -> Result<Option<Vec<Value>>> {
        let table = catalog
            .table(&self.table)
            .ok_or_else(|| Error::Catalog(format!("table `{}` does not exist", self.table)))?;
        loop {
            let Some(row) = self.input.next_tuple(pool, catalog)? else {
                return Ok(None);
            };
            if predicate_matches(&self.predicate, table, &row)? {
                return Ok(Some(row));
            }
        }
    }
}

fn sort_rows(table: &Table, rows: &mut Vec<Vec<Value>>, keys: &[OrderBy]) -> Result<()> {
    let mut keyed: Vec<(Vec<Value>, Vec<Value>)> = Vec::with_capacity(rows.len());
    for row in rows.drain(..) {
        let mut sort_keys = Vec::with_capacity(keys.len());
        for order in keys {
            sort_keys.push(eval_expr(&order.expr, table, &row)?);
        }
        keyed.push((sort_keys, row));
    }
    keyed.sort_by(|(left_keys, _), (right_keys, _)| {
        for (order, (left_key, right_key)) in
            keys.iter().zip(left_keys.iter().zip(right_keys.iter()))
        {
            let cmp = compare_sort_keys(left_key, right_key, order.direction);
            if cmp != std::cmp::Ordering::Equal {
                return cmp;
            }
        }
        std::cmp::Ordering::Equal
    });
    *rows = keyed.into_iter().map(|(_, row)| row).collect();
    Ok(())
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
