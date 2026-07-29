//! Leaf and internal node helpers on slotted index pages.

use chronicle_common::{Error, PageId, RecordId, Result, SlotId};
use chronicle_storage::{PageType, SlottedPage};

use crate::key::compare_encoded_keys;

/// Leaf meta record: next_leaf(u32 LE).
pub fn encode_leaf_meta(next_leaf: Option<PageId>) -> Vec<u8> {
    next_leaf.unwrap_or(PageId(0)).0.to_le_bytes().to_vec()
}

/// Parses leaf meta.
///
/// # Errors
///
/// Returns [`Error::Index`] when the record is truncated.
pub fn decode_leaf_meta(bytes: &[u8]) -> Result<Option<PageId>> {
    let raw = bytes
        .get(..4)
        .ok_or_else(|| Error::Index("truncated leaf meta".to_owned()))?;
    let id = u32::from_le_bytes(raw.try_into().expect("len"));
    Ok(if id == 0 { None } else { Some(PageId(id)) })
}

/// Internal meta record: rightmost child (u32 LE).
pub fn encode_internal_meta(rightmost: PageId) -> Vec<u8> {
    rightmost.0.to_le_bytes().to_vec()
}

/// Parses internal meta.
///
/// # Errors
///
/// Returns [`Error::Index`] when the record is truncated.
pub fn decode_internal_meta(bytes: &[u8]) -> Result<PageId> {
    let raw = bytes
        .get(..4)
        .ok_or_else(|| Error::Index("truncated internal meta".to_owned()))?;
    Ok(PageId(u32::from_le_bytes(raw.try_into().expect("len"))))
}

/// Encodes a leaf entry: key || page_id || slot_id.
#[must_use]
pub fn encode_leaf_entry(key: &[u8], rid: RecordId) -> Vec<u8> {
    let mut out = Vec::with_capacity(key.len() + 6);
    out.extend_from_slice(key);
    out.extend_from_slice(&rid.page_id.0.to_le_bytes());
    out.extend_from_slice(&rid.slot_id.0.to_le_bytes());
    out
}

/// Splits a leaf entry into key and record id.
///
/// # Errors
///
/// Returns [`Error::Index`] when truncated.
pub fn decode_leaf_entry(bytes: &[u8]) -> Result<(Vec<u8>, RecordId)> {
    if bytes.len() < 6 {
        return Err(Error::Index("truncated leaf entry".to_owned()));
    }
    let key = bytes[..bytes.len() - 6].to_vec();
    let page = u32::from_le_bytes(bytes[bytes.len() - 6..bytes.len() - 2].try_into().unwrap());
    let slot = u16::from_le_bytes(bytes[bytes.len() - 2..].try_into().unwrap());
    Ok((key, RecordId::new(PageId(page), SlotId(slot))))
}

/// Encodes an internal separator entry: key || child_page_id.
#[must_use]
pub fn encode_internal_entry(key: &[u8], child: PageId) -> Vec<u8> {
    let mut out = Vec::with_capacity(key.len() + 4);
    out.extend_from_slice(key);
    out.extend_from_slice(&child.0.to_le_bytes());
    out
}

/// Splits an internal entry.
///
/// # Errors
///
/// Returns [`Error::Index`] when truncated.
pub fn decode_internal_entry(bytes: &[u8]) -> Result<(Vec<u8>, PageId)> {
    if bytes.len() < 4 {
        return Err(Error::Index("truncated internal entry".to_owned()));
    }
    let key = bytes[..bytes.len() - 4].to_vec();
    let child = u32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap());
    Ok((key, PageId(child)))
}

/// Leaf entries: encoded key plus heap record id.
pub type LeafEntry = (Vec<u8>, RecordId);

/// Internal separators: encoded key plus child page id.
pub type InternalEntry = (Vec<u8>, PageId);

/// Reads all leaf data entries (skips meta slot 0), sorted by key.
///
/// # Errors
///
/// Returns index/storage errors.
pub fn read_leaf_entries(page: &SlottedPage) -> Result<(Option<PageId>, Vec<LeafEntry>)> {
    ensure_type(page, PageType::IndexLeaf)?;
    let count = page.slot_count()?;
    if count == 0 {
        return Ok((None, Vec::new()));
    }
    let meta = page.get(SlotId(0))?;
    let next = decode_leaf_meta(meta)?;
    let mut entries = Vec::new();
    for idx in 1..count {
        if let Ok(bytes) = page.get(SlotId(idx)) {
            entries.push(decode_leaf_entry(bytes)?);
        }
    }
    entries.sort_by(|a, b| compare_encoded_keys(&a.0, &b.0));
    Ok((next, entries))
}

/// Reads internal separators and rightmost child.
///
/// # Errors
///
/// Returns index/storage errors.
pub fn read_internal_entries(page: &SlottedPage) -> Result<(PageId, Vec<InternalEntry>)> {
    ensure_type(page, PageType::IndexInternal)?;
    let count = page.slot_count()?;
    if count == 0 {
        return Err(Error::Index("internal page missing meta".to_owned()));
    }
    let rightmost = decode_internal_meta(page.get(SlotId(0))?)?;
    let mut entries = Vec::new();
    for idx in 1..count {
        if let Ok(bytes) = page.get(SlotId(idx)) {
            entries.push(decode_internal_entry(bytes)?);
        }
    }
    entries.sort_by(|a, b| compare_encoded_keys(&a.0, &b.0));
    Ok((rightmost, entries))
}

/// Rebuilds a leaf page from meta + sorted entries.
///
/// # Errors
///
/// Returns storage errors when entries do not fit.
pub fn write_leaf_page(
    page: &mut SlottedPage,
    next_leaf: Option<PageId>,
    entries: &[(Vec<u8>, RecordId)],
) -> Result<()> {
    let page_id = page.page_id()?;
    let page_size = page.as_bytes().len();
    *page = SlottedPage::new_index_leaf(page_id, page_size)?;
    page.insert(&encode_leaf_meta(next_leaf))?;
    for (key, rid) in entries {
        page.insert(&encode_leaf_entry(key, *rid))?;
    }
    Ok(())
}

/// Rebuilds an internal page.
///
/// # Errors
///
/// Returns storage errors when entries do not fit.
pub fn write_internal_page(
    page: &mut SlottedPage,
    rightmost: PageId,
    entries: &[(Vec<u8>, PageId)],
) -> Result<()> {
    let page_id = page.page_id()?;
    let page_size = page.as_bytes().len();
    *page = SlottedPage::new_index_internal(page_id, page_size)?;
    page.insert(&encode_internal_meta(rightmost))?;
    for (key, child) in entries {
        page.insert(&encode_internal_entry(key, *child))?;
    }
    Ok(())
}

/// Returns whether leaf entries fit on a page of `page_size`.
#[must_use]
pub fn leaf_entries_fit(
    page_size: usize,
    next: Option<PageId>,
    entries: &[(Vec<u8>, RecordId)],
) -> bool {
    let Ok(mut page) = SlottedPage::new_index_leaf(PageId(1), page_size) else {
        return false;
    };
    write_leaf_page(&mut page, next, entries).is_ok()
}

/// Returns whether internal entries fit.
#[must_use]
pub fn internal_entries_fit(
    page_size: usize,
    rightmost: PageId,
    entries: &[(Vec<u8>, PageId)],
) -> bool {
    let Ok(mut page) = SlottedPage::new_index_internal(PageId(1), page_size) else {
        return false;
    };
    write_internal_page(&mut page, rightmost, entries).is_ok()
}

fn ensure_type(page: &SlottedPage, expected: PageType) -> Result<()> {
    let actual = page.page_type()?;
    if actual != expected {
        return Err(Error::Index(format!(
            "expected {expected:?} page, found {actual:?}"
        )));
    }
    Ok(())
}

/// Chooses the child page for `key` in an internal node.
#[must_use]
pub fn choose_child(rightmost: PageId, entries: &[(Vec<u8>, PageId)], key: &[u8]) -> PageId {
    for (sep, child) in entries {
        if compare_encoded_keys(key, sep) == std::cmp::Ordering::Less {
            return *child;
        }
    }
    rightmost
}
