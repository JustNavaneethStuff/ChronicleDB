//! Maintain table indexes after heap mutations.

use chronicle_common::{Error, RecordId, Result, Value};
use chronicle_index::{delete_key, insert_key, lookup_key};
use chronicle_storage::BufferPool;

use crate::table::{Row, Table};

/// Ensures a unique index (or heap scan fallback) accepts `key` for `column`.
///
/// # Errors
///
/// Returns [`Error::Constraint`] on duplicates.
pub fn check_unique_key(
    pool: &mut BufferPool,
    table: &Table,
    column: usize,
    key: &Value,
    except: Option<RecordId>,
) -> Result<()> {
    if key.is_null() {
        return Ok(());
    }
    if let Some(index) = table
        .indexes
        .iter()
        .find(|idx| idx.unique && idx.column_index == column)
    {
        if let Some(existing) = lookup_key(pool, index.root, key)? {
            if except != Some(existing) {
                return Err(Error::Constraint(format!(
                    "duplicate key value in unique index `{}` on table `{}`",
                    index.name, table.name
                )));
            }
        }
        return Ok(());
    }
    Ok(())
}

/// Inserts `rid` into every index on `table` using values from `row`.
///
/// # Errors
///
/// Returns index/constraint errors.
pub fn index_insert(
    pool: &mut BufferPool,
    table: &mut Table,
    row: &Row,
    rid: RecordId,
) -> Result<()> {
    for i in 0..table.indexes.len() {
        let column = table.indexes[i].column_index;
        let unique = table.indexes[i].unique;
        let root = table.indexes[i].root;
        let key = &row[column];
        if key.is_null() {
            if unique {
                return Err(Error::Constraint(format!(
                    "NULL value in unique index `{}`",
                    table.indexes[i].name
                )));
            }
            continue;
        }
        let new_root = insert_key(pool, root, unique, key, rid)?;
        table.indexes[i].root = new_root;
    }
    Ok(())
}

/// Removes `rid` from every index using values from `row`.
///
/// # Errors
///
/// Returns index errors.
pub fn index_delete(
    pool: &mut BufferPool,
    table: &mut Table,
    row: &Row,
    rid: RecordId,
) -> Result<()> {
    for i in 0..table.indexes.len() {
        let column = table.indexes[i].column_index;
        let unique = table.indexes[i].unique;
        let root = table.indexes[i].root;
        let key = &row[column];
        if key.is_null() {
            continue;
        }
        let new_root = delete_key(pool, root, unique, key, rid)?;
        table.indexes[i].root = new_root;
    }
    Ok(())
}
