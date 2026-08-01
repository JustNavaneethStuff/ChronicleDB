//! B+ tree insert, delete, lookup, and range scan.

use std::cmp::Ordering;

use chronicle_common::{Error, PageId, RecordId, Result, Value};
use chronicle_storage::{BufferPool, PageType};

use crate::key::{compare_encoded_keys, encode_key};
use crate::node::{
    choose_child, internal_entries_fit, leaf_entries_fit, read_internal_entries, read_leaf_entries,
    write_internal_page, write_leaf_page,
};

/// Creates an empty unique/non-unique index (single empty leaf root).
///
/// # Errors
///
/// Returns storage errors from page allocation.
pub fn create_empty_index(pool: &mut BufferPool) -> Result<PageId> {
    let page_id = pool.allocate_index_leaf_page()?;
    let frame = pool.pin(page_id)?;
    {
        let page = pool.get_page_mut(frame)?;
        write_leaf_page(page, None, &[])?;
    }
    pool.mark_dirty(frame)?;
    pool.unpin(frame)?;
    Ok(page_id)
}

/// Looks up a key; for unique indexes returns at most one RID.
///
/// # Errors
///
/// Returns index/storage errors.
pub fn lookup_key(pool: &mut BufferPool, root: PageId, key: &Value) -> Result<Option<RecordId>> {
    let encoded = encode_key(key)?;
    let leaf = find_leaf(pool, root, &encoded)?;
    let frame = pool.pin(leaf)?;
    let result = {
        let page = pool.get_page(frame)?;
        let (_, entries) = read_leaf_entries(page)?;
        Ok(entries
            .into_iter()
            .find(|(k, _)| compare_encoded_keys(k, &encoded) == Ordering::Equal)
            .map(|(_, rid)| rid))
    };
    pool.unpin(frame)?;
    result
}

/// Range scan over `[start, end]` inclusive bounds (`None` = unbounded).
///
/// # Errors
///
/// Returns index/storage errors.
pub fn range_scan(
    pool: &mut BufferPool,
    root: PageId,
    start: Option<&Value>,
    end: Option<&Value>,
) -> Result<Vec<(Vec<u8>, RecordId)>> {
    let start_key = start.map(encode_key).transpose()?;
    let end_key = end.map(encode_key).transpose()?;
    let first = if let Some(ref sk) = start_key {
        find_leaf(pool, root, sk)?
    } else {
        leftmost_leaf(pool, root)?
    };

    let mut out = Vec::new();
    let mut current = Some(first);
    while let Some(page_id) = current {
        let frame = pool.pin(page_id)?;
        let (next, entries) = {
            let page = pool.get_page(frame)?;
            read_leaf_entries(page)?
        };
        pool.unpin(frame)?;
        for (key, rid) in entries {
            if let Some(ref sk) = start_key {
                if compare_encoded_keys(&key, sk) == Ordering::Less {
                    continue;
                }
            }
            if let Some(ref ek) = end_key {
                if compare_encoded_keys(&key, ek) == Ordering::Greater {
                    return Ok(out);
                }
            }
            out.push((key, rid));
        }
        current = next;
    }
    Ok(out)
}

/// Inserts `key -> rid`. Returns the (possibly new) root page id.
///
/// # Errors
///
/// Returns [`Error::Constraint`] on unique violations, or storage/index errors.
pub fn insert_key(
    pool: &mut BufferPool,
    root: PageId,
    unique: bool,
    key: &Value,
    rid: RecordId,
) -> Result<PageId> {
    let encoded = encode_key(key)?;
    match insert_recursive(pool, root, unique, &encoded, rid)? {
        InsertResult::Updated => Ok(root),
        InsertResult::Split {
            separator,
            right_page,
        } => {
            let new_root = pool.allocate_index_internal_page()?;
            let frame = pool.pin(new_root)?;
            {
                let page = pool.get_page_mut(frame)?;
                write_internal_page(page, right_page, &[(separator, root)])?;
            }
            pool.mark_dirty(frame)?;
            pool.unpin(frame)?;
            Ok(new_root)
        }
    }
}

/// Deletes a key/rid pair. Returns the root (unchanged in this phase; no merge).
///
/// # Errors
///
/// Returns index/storage errors.
pub fn delete_key(
    pool: &mut BufferPool,
    root: PageId,
    unique: bool,
    key: &Value,
    rid: RecordId,
) -> Result<PageId> {
    let encoded = encode_key(key)?;
    let leaf = find_leaf(pool, root, &encoded)?;
    let frame = pool.pin(leaf)?;
    {
        let page = pool.get_page_mut(frame)?;
        let (next, mut entries) = read_leaf_entries(page)?;
        let before = entries.len();
        entries.retain(|(k, r)| {
            if compare_encoded_keys(k, &encoded) != Ordering::Equal {
                return true;
            }
            if unique {
                false
            } else {
                *r != rid
            }
        });
        if entries.len() == before {
            pool.unpin(frame)?;
            return Ok(root);
        }
        write_leaf_page(page, next, &entries)?;
    }
    pool.mark_dirty(frame)?;
    pool.unpin(frame)?;
    Ok(root)
}

enum InsertResult {
    Updated,
    Split {
        separator: Vec<u8>,
        right_page: PageId,
    },
}

fn insert_recursive(
    pool: &mut BufferPool,
    page_id: PageId,
    unique: bool,
    key: &[u8],
    rid: RecordId,
) -> Result<InsertResult> {
    let frame = pool.pin(page_id)?;
    let page_type = pool.get_page(frame)?.page_type()?;
    if page_type == PageType::IndexLeaf {
        let result = insert_into_leaf(pool, frame, page_id, unique, key, rid);
        // insert_into_leaf unpins or leaves pinned? We'll unpin here if still pinned.
        // Actually insert_into_leaf should handle unpin.
        return result;
    }

    let (rightmost, entries) = {
        let page = pool.get_page(frame)?;
        read_internal_entries(page)?
    };
    pool.unpin(frame)?;

    let child = choose_child(rightmost, &entries, key);
    match insert_recursive(pool, child, unique, key, rid)? {
        InsertResult::Updated => Ok(InsertResult::Updated),
        InsertResult::Split {
            separator,
            right_page,
        } => insert_into_internal(pool, page_id, separator, child, right_page),
    }
}

fn insert_into_leaf(
    pool: &mut BufferPool,
    frame: usize,
    page_id: PageId,
    unique: bool,
    key: &[u8],
    rid: RecordId,
) -> Result<InsertResult> {
    let page_size = pool.page_size();
    let (next, mut entries) = {
        let page = pool.get_page(frame)?;
        read_leaf_entries(page)?
    };

    if unique
        && entries
            .iter()
            .any(|(k, _)| compare_encoded_keys(k, key) == Ordering::Equal)
    {
        pool.unpin(frame)?;
        return Err(Error::Constraint(
            "duplicate key value violates unique index".to_owned(),
        ));
    }

    entries.push((key.to_vec(), rid));
    entries.sort_by(|a, b| {
        compare_encoded_keys(&a.0, &b.0).then_with(|| a.1.page_id.0.cmp(&b.1.page_id.0))
    });

    if leaf_entries_fit(page_size, next, &entries) {
        {
            let page = pool.get_page_mut(frame)?;
            write_leaf_page(page, next, &entries)?;
        }
        pool.mark_dirty(frame)?;
        pool.unpin(frame)?;
        return Ok(InsertResult::Updated);
    }

    // Split.
    let mid = entries.len() / 2;
    if mid == 0 || mid == entries.len() {
        pool.unpin(frame)?;
        return Err(Error::Index(
            "index entry too large to split onto a page".to_owned(),
        ));
    }
    let right_entries = entries.split_off(mid);
    let separator = right_entries[0].0.clone();
    let right_id = pool.allocate_index_leaf_page()?;

    {
        let page = pool.get_page_mut(frame)?;
        write_leaf_page(page, Some(right_id), &entries)?;
    }
    pool.mark_dirty(frame)?;
    pool.unpin(frame)?;

    let right_frame = pool.pin(right_id)?;
    {
        let page = pool.get_page_mut(right_frame)?;
        write_leaf_page(page, next, &right_entries)?;
    }
    pool.mark_dirty(right_frame)?;
    pool.unpin(right_frame)?;

    let _ = page_id;
    Ok(InsertResult::Split {
        separator,
        right_page: right_id,
    })
}

fn insert_into_internal(
    pool: &mut BufferPool,
    page_id: PageId,
    separator: Vec<u8>,
    left_child: PageId,
    right_child: PageId,
) -> Result<InsertResult> {
    let page_size = pool.page_size();
    insert_into_internal_clean(pool, page_id, page_size, separator, left_child, right_child)
}

fn insert_into_internal_clean(
    pool: &mut BufferPool,
    page_id: PageId,
    page_size: usize,
    separator: Vec<u8>,
    left_child: PageId,
    right_child: PageId,
) -> Result<InsertResult> {
    let frame = pool.pin(page_id)?;
    let (rightmost, entries) = {
        let page = pool.get_page(frame)?;
        read_internal_entries(page)?
    };

    // Build ordered child list with separators between them.
    let mut children: Vec<PageId> = entries.iter().map(|(_, c)| *c).collect();
    children.push(rightmost);

    let mut seps: Vec<Vec<u8>> = entries.into_iter().map(|(k, _)| k).collect();

    let pos = children
        .iter()
        .position(|c| *c == left_child)
        .ok_or_else(|| Error::Index("split child not found in parent".to_owned()))?;
    // left stays at pos; insert right after it; insert separator at pos.
    children.insert(pos + 1, right_child);
    seps.insert(pos, separator);

    // Now children.len() == seps.len() + 1.
    let new_rightmost = children.pop().expect("at least one child");
    let new_entries: Vec<(Vec<u8>, PageId)> = seps.into_iter().zip(children).collect();

    if internal_entries_fit(page_size, new_rightmost, &new_entries) {
        {
            let page = pool.get_page_mut(frame)?;
            write_internal_page(page, new_rightmost, &new_entries)?;
        }
        pool.mark_dirty(frame)?;
        pool.unpin(frame)?;
        return Ok(InsertResult::Updated);
    }

    let mid = new_entries.len() / 2;
    if mid == 0 {
        pool.unpin(frame)?;
        return Err(Error::Index("cannot split internal index page".to_owned()));
    }
    // Promote mid separator; left keeps entries[..mid], right gets entries[mid+1..]
    // left rightmost = entries[mid].child; right's first children from mid+1.
    let promote = new_entries[mid].0.clone();
    let left_rightmost = new_entries[mid].1;
    let left_entries: Vec<(Vec<u8>, PageId)> = new_entries[..mid].to_vec();
    let right_entries: Vec<(Vec<u8>, PageId)> = new_entries[mid + 1..].to_vec();
    let right_id = pool.allocate_index_internal_page()?;

    {
        let page = pool.get_page_mut(frame)?;
        write_internal_page(page, left_rightmost, &left_entries)?;
    }
    pool.mark_dirty(frame)?;
    pool.unpin(frame)?;

    let right_frame = pool.pin(right_id)?;
    {
        let page = pool.get_page_mut(right_frame)?;
        write_internal_page(page, new_rightmost, &right_entries)?;
    }
    pool.mark_dirty(right_frame)?;
    pool.unpin(right_frame)?;

    Ok(InsertResult::Split {
        separator: promote,
        right_page: right_id,
    })
}

fn find_leaf(pool: &mut BufferPool, root: PageId, key: &[u8]) -> Result<PageId> {
    let mut current = root;
    loop {
        let frame = pool.pin(current)?;
        let page_type = pool.get_page(frame)?.page_type()?;
        if page_type == PageType::IndexLeaf {
            pool.unpin(frame)?;
            return Ok(current);
        }
        let (rightmost, entries) = {
            let page = pool.get_page(frame)?;
            read_internal_entries(page)?
        };
        pool.unpin(frame)?;
        current = choose_child(rightmost, &entries, key);
    }
}

fn leftmost_leaf(pool: &mut BufferPool, root: PageId) -> Result<PageId> {
    let mut current = root;
    loop {
        let frame = pool.pin(current)?;
        let page_type = pool.get_page(frame)?.page_type()?;
        if page_type == PageType::IndexLeaf {
            pool.unpin(frame)?;
            return Ok(current);
        }
        let (rightmost, entries) = {
            let page = pool.get_page(frame)?;
            read_internal_entries(page)?
        };
        pool.unpin(frame)?;
        current = entries.first().map_or(rightmost, |(_, child)| *child);
    }
}
