//! Heap table operations on slotted pages.

use chronicle_common::{Error, RecordId, Result, Value};
use chronicle_storage::{decode_row, encode_row, FileManager};

use crate::table::{Row, Table};

/// Scans all live rows in a table's heap pages.
///
/// # Errors
///
/// Returns storage or codec errors.
pub fn scan_table(file: &mut FileManager, table: &Table) -> Result<Vec<(RecordId, Row)>> {
    let mut out = Vec::new();
    for &page_id in &table.heap_pages {
        let page = file.read_heap_page(page_id)?;
        let count = page.slot_count()?;
        for slot_idx in 0..count {
            let slot = chronicle_common::SlotId(slot_idx);
            if let Ok(bytes) = page.get(slot) {
                let row = decode_row(bytes)?;
                out.push((RecordId::new(page_id, slot), row));
            }
        }
    }
    Ok(out)
}

/// Inserts a row into the table heap, allocating a new page when needed.
///
/// # Errors
///
/// Returns constraint, storage, or codec errors.
pub fn insert_row(file: &mut FileManager, table: &mut Table, row: &Row) -> Result<RecordId> {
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
        for (_, existing) in scan_table(file, table)? {
            if &existing[pk] == key {
                return Err(Error::Constraint(format!(
                    "duplicate primary key value {key} in table `{}`",
                    table.name
                )));
            }
        }
    }

    let encoded = encode_row(row)?;
    if table.heap_pages.is_empty() {
        let page_id = file.allocate_heap_page()?;
        table.heap_pages.push(page_id);
    }

    let mut allocated_fresh = false;
    loop {
        let page_id = *table
            .heap_pages
            .last()
            .ok_or_else(|| Error::Internal("heap page list empty".to_owned()))?;
        let mut page = file.read_heap_page(page_id)?;
        match page.insert(&encoded) {
            Ok(slot) => {
                file.write_heap_page(&page)?;
                return Ok(RecordId::new(page_id, slot));
            }
            Err(err) if is_insufficient_space(&err) => {
                if allocated_fresh {
                    return Err(Error::Storage(format!(
                        "row is too large to fit on a {}-byte page",
                        file.page_size()
                    )));
                }
                let page_id = file.allocate_heap_page()?;
                table.heap_pages.push(page_id);
                allocated_fresh = true;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Deletes a row by record id.
///
/// # Errors
///
/// Returns storage errors when the page/slot is invalid.
pub fn delete_record(file: &mut FileManager, rid: RecordId) -> Result<()> {
    let mut page = file.read_heap_page(rid.page_id)?;
    page.delete(rid.slot_id)?;
    file.write_heap_page(&page)
}

/// Updates a row by record id.
///
/// # Errors
///
/// Returns storage or codec errors.
pub fn update_record(file: &mut FileManager, rid: RecordId, row: &[Value]) -> Result<()> {
    let encoded = encode_row(row)?;
    let mut page = file.read_heap_page(rid.page_id)?;
    page.update(rid.slot_id, &encoded)?;
    file.write_heap_page(&page)
}

/// Updates in place or relocates by deleting and inserting into the table heap.
///
/// # Errors
///
/// Returns storage, codec, or constraint errors.
pub fn update_row(
    file: &mut FileManager,
    table: &mut Table,
    rid: RecordId,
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
        for (existing_rid, existing) in scan_table(file, table)? {
            if existing_rid != rid && &existing[pk] == key {
                return Err(Error::Constraint(format!(
                    "duplicate primary key value {key} in table `{}`",
                    table.name
                )));
            }
        }
    }

    match update_record(file, rid, row) {
        Ok(()) => Ok(rid),
        Err(err) if is_insufficient_space(&err) => {
            delete_record(file, rid)?;
            insert_row(file, table, row)
        }
        Err(err) => Err(err),
    }
}

fn is_insufficient_space(err: &Error) -> bool {
    matches!(err, Error::Storage(msg) if msg.contains("insufficient space"))
}
