//! Heap table operations through the buffer pool.

use chronicle_common::{Error, RecordId, Result, Value};
use chronicle_storage::{decode_row, encode_row, BufferPool};

use crate::index_maint::{check_unique_key, index_delete, index_insert};
use crate::table::{Row, Table};

/// Scans all live rows in a table's heap pages.
///
/// # Errors
///
/// Returns storage or codec errors.
pub fn scan_table(pool: &mut BufferPool, table: &Table) -> Result<Vec<(RecordId, Row)>> {
    let mut out = Vec::new();
    for &page_id in &table.heap_pages {
        let frame = pool.pin(page_id)?;
        {
            let page = pool.get_page(frame)?;
            let count = page.slot_count()?;
            for slot_idx in 0..count {
                let slot = chronicle_common::SlotId(slot_idx);
                if let Ok(bytes) = page.get(slot) {
                    let row = decode_row(bytes)?;
                    out.push((RecordId::new(page_id, slot), row));
                }
            }
        }
        pool.unpin(frame)?;
    }
    Ok(out)
}

/// Fetches a single live row by record id.
///
/// # Errors
///
/// Returns storage or codec errors when the slot is missing or deleted.
pub fn fetch_row(pool: &mut BufferPool, rid: RecordId) -> Result<Row> {
    let frame = pool.pin(rid.page_id)?;
    let result = {
        let page = pool.get_page(frame)?;
        let bytes = page
            .get(rid.slot_id)
            .map_err(|_| Error::Storage(format!("record {rid} is missing or deleted")))?;
        decode_row(bytes)
    };
    pool.unpin(frame)?;
    result
}

/// Inserts a row into the table heap, allocating a new page when needed.
///
/// # Errors
///
/// Returns constraint, storage, or codec errors.
pub fn insert_row(pool: &mut BufferPool, table: &mut Table, row: &Row) -> Result<RecordId> {
    if row.len() != table.columns.len() {
        return Err(Error::Internal(format!(
            "row has {} values but table `{}` has {} columns",
            row.len(),
            table.name,
            table.columns.len()
        )));
    }

    if let Some(pk) = table.primary_key {
        let key = &row[pk];
        if key.is_null() {
            return Err(Error::Constraint(format!(
                "NULL value in PRIMARY KEY column `{}.{}`",
                table.name, table.columns[pk].name
            )));
        }
        let has_pk_index = table
            .indexes
            .iter()
            .any(|idx| idx.unique && idx.column_index == pk);
        if has_pk_index {
            check_unique_key(pool, table, pk, key, None)?;
        } else {
            for (_, existing) in scan_table(pool, table)? {
                if &existing[pk] == key {
                    return Err(Error::Constraint(format!(
                        "duplicate primary key value {key} in table `{}`",
                        table.name
                    )));
                }
            }
        }
    }

    for index in &table.indexes {
        if index.unique && table.primary_key != Some(index.column_index) {
            check_unique_key(
                pool,
                table,
                index.column_index,
                &row[index.column_index],
                None,
            )?;
        }
    }

    let encoded = encode_row(row)?;
    if table.heap_pages.is_empty() {
        let page_id = pool.allocate_heap_page()?;
        table.heap_pages.push(page_id);
    }

    let mut allocated_fresh = false;
    let rid = loop {
        let page_id = *table
            .heap_pages
            .last()
            .ok_or_else(|| Error::Internal("heap page list empty".to_owned()))?;
        let frame = pool.pin(page_id)?;
        let insert_result = pool.get_page_mut(frame)?.insert(&encoded);
        match insert_result {
            Ok(slot) => {
                pool.mark_dirty(frame)?;
                pool.unpin(frame)?;
                break RecordId::new(page_id, slot);
            }
            Err(err) if is_insufficient_space(&err) => {
                pool.unpin(frame)?;
                if allocated_fresh {
                    return Err(Error::Storage(format!(
                        "row is too large to fit on a {}-byte page",
                        pool.page_size()
                    )));
                }
                let page_id = pool.allocate_heap_page()?;
                table.heap_pages.push(page_id);
                allocated_fresh = true;
            }
            Err(err) => {
                pool.unpin(frame)?;
                return Err(err);
            }
        }
    };

    index_insert(pool, table, row, rid)?;
    Ok(rid)
}

/// Deletes a row by record id and updates indexes using `row`.
///
/// # Errors
///
/// Returns storage errors when the page/slot is invalid.
pub fn delete_record(
    pool: &mut BufferPool,
    table: &mut Table,
    rid: RecordId,
    row: &Row,
) -> Result<()> {
    index_delete(pool, table, row, rid)?;
    let frame = pool.pin(rid.page_id)?;
    let result = pool.get_page_mut(frame)?.delete(rid.slot_id);
    match result {
        Ok(()) => {
            pool.mark_dirty(frame)?;
            pool.unpin(frame)?;
            Ok(())
        }
        Err(err) => {
            pool.unpin(frame)?;
            Err(err)
        }
    }
}

/// Updates a row by record id.
///
/// # Errors
///
/// Returns storage or codec errors.
pub fn update_record(pool: &mut BufferPool, rid: RecordId, row: &[Value]) -> Result<()> {
    let encoded = encode_row(row)?;
    let frame = pool.pin(rid.page_id)?;
    let result = pool.get_page_mut(frame)?.update(rid.slot_id, &encoded);
    match result {
        Ok(()) => {
            pool.mark_dirty(frame)?;
            pool.unpin(frame)?;
            Ok(())
        }
        Err(err) => {
            pool.unpin(frame)?;
            Err(err)
        }
    }
}

/// Updates in place or relocates by deleting and inserting into the table heap.
///
/// # Errors
///
/// Returns storage, codec, or constraint errors.
pub fn update_row(
    pool: &mut BufferPool,
    table: &mut Table,
    rid: RecordId,
    old_row: &Row,
    row: &Row,
) -> Result<RecordId> {
    if let Some(pk) = table.primary_key {
        let key = &row[pk];
        if key.is_null() {
            return Err(Error::Constraint(format!(
                "NULL value in PRIMARY KEY column `{}.{}`",
                table.name, table.columns[pk].name
            )));
        }
        let has_pk_index = table
            .indexes
            .iter()
            .any(|idx| idx.unique && idx.column_index == pk);
        if has_pk_index {
            check_unique_key(pool, table, pk, key, Some(rid))?;
        } else {
            for (existing_rid, existing) in scan_table(pool, table)? {
                if existing_rid != rid && &existing[pk] == key {
                    return Err(Error::Constraint(format!(
                        "duplicate primary key value {key} in table `{}`",
                        table.name
                    )));
                }
            }
        }
    }

    for index in &table.indexes {
        if index.unique && table.primary_key != Some(index.column_index) {
            check_unique_key(
                pool,
                table,
                index.column_index,
                &row[index.column_index],
                Some(rid),
            )?;
        }
    }

    index_delete(pool, table, old_row, rid)?;

    match update_record(pool, rid, row) {
        Ok(()) => {
            index_insert(pool, table, row, rid)?;
            Ok(rid)
        }
        Err(err) if is_insufficient_space(&err) => {
            // Old index entries already removed; remove heap record and re-insert.
            let frame = pool.pin(rid.page_id)?;
            let _ = pool.get_page_mut(frame)?.delete(rid.slot_id);
            pool.mark_dirty(frame)?;
            pool.unpin(frame)?;
            insert_row(pool, table, row)
        }
        Err(err) => {
            // Best-effort restore of old index entries.
            let _ = index_insert(pool, table, old_row, rid);
            Err(err)
        }
    }
}

fn is_insufficient_space(err: &Error) -> bool {
    matches!(err, Error::Storage(msg) if msg.contains("insufficient space"))
}
