//! Volcano-style execution of physical plans.

use std::collections::BTreeMap;

use chronicle_catalog::{fetch_row, names_eq, scan_table, Catalog, Table};
use chronicle_common::{Error, Result, Value};
use chronicle_index::{lookup_key, range_scan};
use chronicle_sql::{Expr, OrderBy, OrderDirection, SelectItem};
use chronicle_storage::BufferPool;

use crate::eval::{
    compare_values, eval_constant, eval_expr_flat, eval_expr_parts, predicate_matches_parts,
    RowPart,
};
use crate::plan::{AggCall, AggOutput, PhysicalPlan};

/// Describes one table fragment inside a concatenated tuple.
#[derive(Debug, Clone)]
struct Binding {
    bind: String,
    table: String,
    offset: usize,
    len: usize,
}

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
    fn bindings(&self) -> &[Binding];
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
    NestedLoopJoin(JoinIter),
    Aggregate(AggregateIter),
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
            Self::NestedLoopJoin(i) => i.columns(),
            Self::Aggregate(i) => i.columns(),
        }
    }

    fn bindings(&self) -> &[Binding] {
        match self {
            Self::SeqScan(i) => i.bindings(),
            Self::IndexLookup(i) => i.bindings(),
            Self::IndexRange(i) => i.bindings(),
            Self::Filter(i) => i.bindings(),
            Self::Sort(i) => i.bindings(),
            Self::Limit(i) => i.bindings(),
            Self::Project(i) => i.bindings(),
            Self::NestedLoopJoin(i) => i.bindings(),
            Self::Aggregate(i) => i.bindings(),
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
            Self::NestedLoopJoin(i) => i.next_tuple(pool, catalog),
            Self::Aggregate(i) => i.next_tuple(pool, catalog),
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
        PhysicalPlan::SeqScan { table, alias } => {
            let table_meta = require_table(catalog, table)?;
            let rows = scan_table(pool, table_meta)?
                .into_iter()
                .map(|(_, row)| row)
                .collect();
            Ok(PlanIter::SeqScan(scan_iter(
                table_meta,
                alias.clone(),
                rows,
            )))
        }
        PhysicalPlan::IndexLookup {
            table,
            alias,
            root,
            key,
            ..
        } => {
            let table_meta = require_table(catalog, table)?;
            let mut rows = Vec::new();
            if let Some(rid) = lookup_key(pool, *root, key)? {
                rows.push(fetch_row(pool, rid)?);
            }
            Ok(PlanIter::IndexLookup(IndexLookupIter {
                inner: scan_iter(table_meta, alias.clone(), rows),
            }))
        }
        PhysicalPlan::IndexRange {
            table,
            alias,
            root,
            start,
            end,
            ..
        } => {
            let table_meta = require_table(catalog, table)?;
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
                inner: scan_iter(table_meta, alias.clone(), rows),
            }))
        }
        PhysicalPlan::Filter { input, predicate } => {
            let input = Box::new(build_iterator(pool, catalog, input)?);
            Ok(PlanIter::Filter(FilterIter {
                columns: input.columns().to_vec(),
                bindings: input.bindings().to_vec(),
                input,
                predicate: predicate.clone(),
            }))
        }
        PhysicalPlan::Sort { input, keys } => {
            let mut child = build_iterator(pool, catalog, input)?;
            let columns = child.columns().to_vec();
            let bindings = child.bindings().to_vec();
            let mut rows = Vec::new();
            while let Some(row) = child.next_tuple(pool, catalog)? {
                rows.push(row);
            }
            sort_rows(catalog, &bindings, &columns, &mut rows, keys)?;
            Ok(PlanIter::Sort(SortIter {
                columns,
                bindings,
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
            let bindings = child.bindings().to_vec();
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
                bindings,
                rows: sliced,
                pos: 0,
            }))
        }
        PhysicalPlan::Project { input, items } => {
            let mut child = build_iterator(pool, catalog, input)?;
            let bindings = child.bindings().to_vec();
            let (columns, projectors) = plan_projection(catalog, &bindings, items)?;
            let mut rows = Vec::new();
            while let Some(row) = child.next_tuple(pool, catalog)? {
                let mut out = Vec::with_capacity(projectors.len());
                for projector in &projectors {
                    out.push(projector.eval(catalog, &bindings, &row)?);
                }
                rows.push(out);
            }
            Ok(PlanIter::Project(ProjectIter {
                columns,
                rows,
                pos: 0,
            }))
        }
        PhysicalPlan::NestedLoopJoin {
            left,
            right,
            on,
            left_bind,
            right_bind,
            left_table,
            right_table,
            ..
        } => {
            let mut left_iter = build_iterator(pool, catalog, left)?;
            let mut right_iter = build_iterator(pool, catalog, right)?;
            let left_bindings = left_iter.bindings().to_vec();
            let right_bindings = right_iter.bindings().to_vec();
            let left_width = left_iter.columns().len();
            let mut left_rows = Vec::new();
            while let Some(row) = left_iter.next_tuple(pool, catalog)? {
                left_rows.push(row);
            }
            let mut right_rows = Vec::new();
            while let Some(row) = right_iter.next_tuple(pool, catalog)? {
                right_rows.push(row);
            }

            let mut columns = Vec::new();
            let left_table_meta = require_table(catalog, left_table)?;
            let right_table_meta = require_table(catalog, right_table)?;
            for col in &left_table_meta.columns {
                columns.push(format!("{left_bind}.{}", col.name));
            }
            for col in &right_table_meta.columns {
                columns.push(format!("{right_bind}.{}", col.name));
            }

            let mut bindings = left_bindings;
            let right_offset = left_width;
            for mut b in right_bindings {
                b.offset += right_offset;
                // Prefer the join bind names from the plan.
                if names_eq(&b.table, right_table) {
                    b.bind.clone_from(right_bind);
                }
                bindings.push(b);
            }
            // Ensure bind names match join clause even for simple scans.
            if let Some(b) = bindings.iter_mut().find(|b| names_eq(&b.table, left_table)) {
                b.bind.clone_from(left_bind);
            }
            if let Some(b) = bindings
                .iter_mut()
                .find(|b| names_eq(&b.table, right_table))
            {
                b.bind.clone_from(right_bind);
            }

            let mut joined = Vec::new();
            for left_row in &left_rows {
                for right_row in &right_rows {
                    let mut row = left_row.clone();
                    row.extend(right_row.iter().cloned());
                    let parts = row_parts(catalog, &bindings, &row)?;
                    if predicate_matches_parts(on, &parts)? {
                        joined.push(row);
                    }
                }
            }

            Ok(PlanIter::NestedLoopJoin(JoinIter {
                columns,
                bindings,
                rows: joined,
                pos: 0,
            }))
        }
        PhysicalPlan::Aggregate {
            input,
            group_by,
            output,
        } => {
            let mut child = build_iterator(pool, catalog, input)?;
            let bindings = child.bindings().to_vec();
            let mut input_rows = Vec::new();
            while let Some(row) = child.next_tuple(pool, catalog)? {
                input_rows.push(row);
            }
            let (columns, rows) = run_aggregate(catalog, &bindings, &input_rows, group_by, output)?;
            Ok(PlanIter::Aggregate(AggregateIter {
                columns,
                rows,
                pos: 0,
            }))
        }
    }
}

fn require_table<'a>(catalog: &'a Catalog, name: &str) -> Result<&'a Table> {
    catalog
        .table(name)
        .ok_or_else(|| Error::Catalog(format!("table `{name}` does not exist")))
}

fn scan_iter(table: &Table, alias: Option<String>, rows: Vec<Vec<Value>>) -> SeqScanIter {
    let bind = alias.unwrap_or_else(|| table.name.clone());
    let columns: Vec<String> = table.columns.iter().map(|c| c.name.clone()).collect();
    let bindings = vec![Binding {
        bind,
        table: table.name.clone(),
        offset: 0,
        len: columns.len(),
    }];
    SeqScanIter {
        columns,
        bindings,
        rows,
        pos: 0,
    }
}

fn row_parts<'a>(
    catalog: &'a Catalog,
    bindings: &'a [Binding],
    row: &'a [Value],
) -> Result<Vec<RowPart<'a>>> {
    let mut parts = Vec::with_capacity(bindings.len());
    for binding in bindings {
        let table = require_table(catalog, &binding.table)?;
        let end = binding.offset + binding.len;
        let slice = row.get(binding.offset..end).ok_or_else(|| {
            Error::Internal(format!(
                "row too short for binding {} (need {end}, have {})",
                binding.bind,
                row.len()
            ))
        })?;
        parts.push(RowPart {
            bind: binding.bind.as_str(),
            table,
            row: slice,
        });
    }
    Ok(parts)
}

struct SeqScanIter {
    columns: Vec<String>,
    bindings: Vec<Binding>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct IndexLookupIter {
    inner: SeqScanIter,
}
struct IndexRangeIter {
    inner: SeqScanIter,
}
struct FilterIter {
    columns: Vec<String>,
    bindings: Vec<Binding>,
    input: Box<PlanIter>,
    predicate: Expr,
}
struct SortIter {
    columns: Vec<String>,
    bindings: Vec<Binding>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct LimitIter {
    columns: Vec<String>,
    bindings: Vec<Binding>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct ProjectIter {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct JoinIter {
    columns: Vec<String>,
    bindings: Vec<Binding>,
    rows: Vec<Vec<Value>>,
    pos: usize,
}
struct AggregateIter {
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
            fn bindings(&self) -> &[Binding] {
                &self.bindings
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
impl_vec_iter!(SortIter);
impl_vec_iter!(LimitIter);
impl_vec_iter!(JoinIter);

impl TupleIter for ProjectIter {
    fn columns(&self) -> &[String] {
        &self.columns
    }
    fn bindings(&self) -> &[Binding] {
        &[]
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

impl TupleIter for AggregateIter {
    fn columns(&self) -> &[String] {
        &self.columns
    }
    fn bindings(&self) -> &[Binding] {
        &[]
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

impl TupleIter for IndexLookupIter {
    fn columns(&self) -> &[String] {
        self.inner.columns()
    }
    fn bindings(&self) -> &[Binding] {
        self.inner.bindings()
    }
    fn next_tuple(
        &mut self,
        pool: &mut BufferPool,
        catalog: &Catalog,
    ) -> Result<Option<Vec<Value>>> {
        self.inner.next_tuple(pool, catalog)
    }
}

impl TupleIter for IndexRangeIter {
    fn columns(&self) -> &[String] {
        self.inner.columns()
    }
    fn bindings(&self) -> &[Binding] {
        self.inner.bindings()
    }
    fn next_tuple(
        &mut self,
        pool: &mut BufferPool,
        catalog: &Catalog,
    ) -> Result<Option<Vec<Value>>> {
        self.inner.next_tuple(pool, catalog)
    }
}

impl TupleIter for FilterIter {
    fn columns(&self) -> &[String] {
        &self.columns
    }

    fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    fn next_tuple(
        &mut self,
        pool: &mut BufferPool,
        catalog: &Catalog,
    ) -> Result<Option<Vec<Value>>> {
        loop {
            let Some(row) = self.input.next_tuple(pool, catalog)? else {
                return Ok(None);
            };
            let parts = row_parts(catalog, &self.bindings, &row)?;
            if predicate_matches_parts(&self.predicate, &parts)? {
                return Ok(Some(row));
            }
        }
    }
}

fn sort_rows(
    catalog: &Catalog,
    bindings: &[Binding],
    columns: &[String],
    rows: &mut Vec<Vec<Value>>,
    keys: &[OrderBy],
) -> Result<()> {
    let mut keyed: Vec<(Vec<Value>, Vec<Value>)> = Vec::with_capacity(rows.len());
    for row in rows.drain(..) {
        let mut sort_keys = Vec::with_capacity(keys.len());
        for order in keys {
            let value = if bindings.is_empty() {
                eval_expr_flat(&order.expr, columns, &row)?
            } else {
                let parts = row_parts(catalog, bindings, &row)?;
                eval_expr_parts(&order.expr, &parts)?
            };
            sort_keys.push(value);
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
    fn eval(&self, catalog: &Catalog, bindings: &[Binding], row: &[Value]) -> Result<Value> {
        match self {
            Self::Column(idx) => row
                .get(*idx)
                .cloned()
                .ok_or_else(|| Error::Internal(format!("missing column {idx}"))),
            Self::Expr(expr) => {
                let parts = row_parts(catalog, bindings, row)?;
                eval_expr_parts(expr, &parts)
            }
        }
    }
}

fn plan_projection(
    catalog: &Catalog,
    bindings: &[Binding],
    items: &[SelectItem],
) -> Result<(Vec<String>, Vec<Projector>)> {
    let mut columns = Vec::new();
    let mut projectors = Vec::new();

    for item in items {
        match item {
            SelectItem::Wildcard { .. } => {
                if bindings.is_empty() {
                    return Err(Error::Query(
                        "SELECT * is not supported in this context".to_owned(),
                    ));
                }
                if bindings.len() == 1 {
                    let table = require_table(catalog, &bindings[0].table)?;
                    for (idx, column) in table.columns.iter().enumerate() {
                        columns.push(column.name.clone());
                        projectors.push(Projector::Column(bindings[0].offset + idx));
                    }
                } else {
                    for binding in bindings {
                        let table = require_table(catalog, &binding.table)?;
                        for (idx, column) in table.columns.iter().enumerate() {
                            columns.push(format!("{}.{}", binding.bind, column.name));
                            projectors.push(Projector::Column(binding.offset + idx));
                        }
                    }
                }
            }
            SelectItem::Expr { expr, alias } => {
                let name = alias
                    .as_ref()
                    .map_or_else(|| default_select_name(expr), |a| a.name.clone());
                columns.push(name);
                if let Expr::Ident(ident) = expr {
                    if let Some(idx) = resolve_unique_column(catalog, bindings, &ident.name)? {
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

fn resolve_unique_column(
    catalog: &Catalog,
    bindings: &[Binding],
    name: &str,
) -> Result<Option<usize>> {
    let mut found = None;
    for binding in bindings {
        let table = require_table(catalog, &binding.table)?;
        if let Some(idx) = table.column_index(name) {
            if found.is_some() {
                return Ok(None);
            }
            found = Some(binding.offset + idx);
        }
    }
    Ok(found)
}

fn default_select_name(expr: &Expr) -> String {
    match expr {
        Expr::Ident(ident) => ident.name.clone(),
        Expr::Qualified {
            qualifier, name, ..
        } => format!("{}.{}", qualifier.name, name.name),
        Expr::Call {
            name, args, star, ..
        } => {
            if *star {
                format!("{}(*)", name.name)
            } else {
                let a: Vec<String> = args.iter().map(default_select_name).collect();
                format!("{}({})", name.name, a.join(", "))
            }
        }
        _ => "?column?".to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GroupKey(Vec<KeyPart>);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum KeyPart {
    Null,
    Integer(i64),
    Float(u64),
    Boolean(bool),
    Text(String),
}

impl KeyPart {
    fn from_value(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Integer(v) => Self::Integer(*v),
            Value::Float(v) => Self::Float(v.to_bits()),
            Value::Boolean(v) => Self::Boolean(*v),
            Value::Text(v) => Self::Text(v.clone()),
        }
    }

    fn into_value(self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Integer(v) => Value::Integer(v),
            Self::Float(bits) => Value::Float(f64::from_bits(bits)),
            Self::Boolean(v) => Value::Boolean(v),
            Self::Text(v) => Value::Text(v),
        }
    }
}

struct AggState {
    count_star: i64,
    count: i64,
    sum: Option<Value>,
    min: Option<Value>,
    max: Option<Value>,
}

impl AggState {
    fn new() -> Self {
        Self {
            count_star: 0,
            count: 0,
            sum: None,
            min: None,
            max: None,
        }
    }
}

fn run_aggregate(
    catalog: &Catalog,
    bindings: &[Binding],
    rows: &[Vec<Value>],
    group_by: &[Expr],
    output: &[AggOutput],
) -> Result<(Vec<String>, Vec<Vec<Value>>)> {
    let columns: Vec<String> = output
        .iter()
        .map(|o| match o {
            AggOutput::Group { expr, alias } => {
                alias.clone().unwrap_or_else(|| default_select_name(expr))
            }
            AggOutput::Agg { call, alias } => {
                alias.clone().unwrap_or_else(|| agg_default_name(call))
            }
        })
        .collect();

    // Global aggregate with no groups and no input rows still yields one row.
    if group_by.is_empty() {
        let mut states: Vec<AggState> = output.iter().map(|_| AggState::new()).collect();
        for row in rows {
            let parts = row_parts(catalog, bindings, row)?;
            for (slot, out) in output.iter().enumerate() {
                if let AggOutput::Agg { call, .. } = out {
                    update_agg(&mut states[slot], call, &parts)?;
                }
            }
        }
        let mut out_row = Vec::with_capacity(output.len());
        for (slot, out) in output.iter().enumerate() {
            match out {
                AggOutput::Group { .. } => {
                    return Err(Error::Internal(
                        "GROUP BY expression in global aggregate".to_owned(),
                    ));
                }
                AggOutput::Agg { call, .. } => out_row.push(finish_agg(call, &states[slot])),
            }
        }
        return Ok((columns, vec![out_row]));
    }

    let mut groups: BTreeMap<GroupKey, Vec<AggState>> = BTreeMap::new();
    for row in rows {
        let parts = row_parts(catalog, bindings, row)?;
        let mut key_parts = Vec::with_capacity(group_by.len());
        for g in group_by {
            key_parts.push(KeyPart::from_value(&eval_expr_parts(g, &parts)?));
        }
        let key = GroupKey(key_parts);
        let states = groups
            .entry(key)
            .or_insert_with(|| output.iter().map(|_| AggState::new()).collect());
        for (slot, out) in output.iter().enumerate() {
            if let AggOutput::Agg { call, .. } = out {
                update_agg(&mut states[slot], call, &parts)?;
            }
        }
    }

    let mut result = Vec::with_capacity(groups.len());
    for (key, states) in groups {
        let mut out_row = Vec::with_capacity(output.len());
        for (slot, out) in output.iter().enumerate() {
            match out {
                AggOutput::Group { expr, .. } => {
                    let idx = group_by
                        .iter()
                        .position(|g| exprs_equal(g, expr))
                        .ok_or_else(|| {
                            Error::Internal("GROUP BY output missing from key".to_owned())
                        })?;
                    out_row.push(key.0[idx].clone().into_value());
                }
                AggOutput::Agg { call, .. } => out_row.push(finish_agg(call, &states[slot])),
            }
        }
        result.push(out_row);
    }
    Ok((columns, result))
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

fn agg_default_name(call: &AggCall) -> String {
    match call {
        AggCall::CountStar => "COUNT(*)".to_owned(),
        AggCall::Count(expr) => format!("COUNT({})", default_select_name(expr)),
        AggCall::Sum(expr) => format!("SUM({})", default_select_name(expr)),
        AggCall::Min(expr) => format!("MIN({})", default_select_name(expr)),
        AggCall::Max(expr) => format!("MAX({})", default_select_name(expr)),
    }
}

fn update_agg(state: &mut AggState, call: &AggCall, parts: &[RowPart<'_>]) -> Result<()> {
    state.count_star += 1;
    match call {
        AggCall::CountStar => Ok(()),
        AggCall::Count(expr) => {
            let v = eval_expr_parts(expr, parts)?;
            if !v.is_null() {
                state.count += 1;
            }
            Ok(())
        }
        AggCall::Sum(expr) => {
            let v = eval_expr_parts(expr, parts)?;
            if v.is_null() {
                return Ok(());
            }
            state.sum = Some(match state.sum.take() {
                None => v,
                Some(prev) => add_values(prev, v)?,
            });
            Ok(())
        }
        AggCall::Min(expr) => {
            let v = eval_expr_parts(expr, parts)?;
            if v.is_null() {
                return Ok(());
            }
            state.min = Some(match state.min.take() {
                None => v,
                Some(prev) => min_value(prev, v)?,
            });
            Ok(())
        }
        AggCall::Max(expr) => {
            let v = eval_expr_parts(expr, parts)?;
            if v.is_null() {
                return Ok(());
            }
            state.max = Some(match state.max.take() {
                None => v,
                Some(prev) => max_value(prev, v)?,
            });
            Ok(())
        }
    }
}

fn finish_agg(call: &AggCall, state: &AggState) -> Value {
    match call {
        AggCall::CountStar => Value::Integer(state.count_star),
        AggCall::Count(_) => Value::Integer(state.count),
        AggCall::Sum(_) => state.sum.clone().unwrap_or(Value::Null),
        AggCall::Min(_) => state.min.clone().unwrap_or(Value::Null),
        AggCall::Max(_) => state.max.clone().unwrap_or(Value::Null),
    }
}

fn add_values(left: Value, right: Value) -> Result<Value> {
    match (left, right) {
        (Value::Integer(a), Value::Integer(b)) => a
            .checked_add(b)
            .map(Value::Integer)
            .ok_or_else(|| Error::Query("SUM overflow".to_owned())),
        (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a + b)),
        (l, r) => Err(Error::Query(format!(
            "SUM requires matching numeric types, found {l} and {r}"
        ))),
    }
}

fn min_value(left: Value, right: Value) -> Result<Value> {
    match compare_values(&left, &right)? {
        std::cmp::Ordering::Greater => Ok(right),
        _ => Ok(left),
    }
}

fn max_value(left: Value, right: Value) -> Result<Value> {
    match compare_values(&left, &right)? {
        std::cmp::Ordering::Less => Ok(right),
        _ => Ok(left),
    }
}
