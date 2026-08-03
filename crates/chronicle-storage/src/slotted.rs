//! Slotted heap pages with a slot directory and variable-length records.
//!
//! # Layout (little-endian)
//!
//! ```text
//! 0..16     page header
//! 16..lower slot directory (4 bytes each: offset u16, length u16)
//! lower..upper free space
//! upper..end  record bytes (packed toward the end of the page)
//! ```
//!
//! Deleted slots keep their index (`RecordId` stability) with `length == 0`.
//! Compaction rewrites live records tightly and preserves slot indices.

use chronicle_common::{Error, PageId, Result, SlotId};

use crate::checksum::crc32;
use crate::page::{
    page_id_raw, read_u16, read_u32, usize_as_u16, validate_page_size, write_u16, write_u32,
    PageType, PAGE_HEADER_LEN, SLOT_ENTRY_LEN,
};

const OFFSET_PAGE_ID: usize = 0;
const OFFSET_PAGE_TYPE: usize = 4;
const OFFSET_FLAGS: usize = 5;
const OFFSET_SLOT_COUNT: usize = 6;
const OFFSET_LOWER: usize = 8;
const OFFSET_UPPER: usize = 10;
const OFFSET_CHECKSUM: usize = 12;

/// In-memory slotted page.
#[derive(Debug, Clone)]
pub struct SlottedPage {
    data: Vec<u8>,
}

impl SlottedPage {
    /// Creates an empty heap page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when `page_size` is invalid.
    pub fn new_heap(page_id: PageId, page_size: usize) -> Result<Self> {
        Self::new_slotted(page_id, page_size, PageType::Heap)
    }

    /// Creates an empty index leaf page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when `page_size` is invalid.
    pub fn new_index_leaf(page_id: PageId, page_size: usize) -> Result<Self> {
        Self::new_slotted(page_id, page_size, PageType::IndexLeaf)
    }

    /// Creates an empty index internal page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when `page_size` is invalid.
    pub fn new_index_internal(page_id: PageId, page_size: usize) -> Result<Self> {
        Self::new_slotted(page_id, page_size, PageType::IndexInternal)
    }

    fn new_slotted(page_id: PageId, page_size: usize, page_type: PageType) -> Result<Self> {
        validate_page_size(page_size)?;
        if !page_type.is_slotted() {
            return Err(Error::Storage(format!(
                "page type {page_type:?} is not a slotted page"
            )));
        }
        let mut data = vec![0_u8; page_size];
        write_u32(&mut data, OFFSET_PAGE_ID, page_id_raw(page_id))?;
        data[OFFSET_PAGE_TYPE] = page_type as u8;
        data[OFFSET_FLAGS] = 0;
        write_u16(&mut data, OFFSET_SLOT_COUNT, 0)?;
        write_u16(&mut data, OFFSET_LOWER, usize_as_u16(PAGE_HEADER_LEN)?)?;
        write_u16(&mut data, OFFSET_UPPER, usize_as_u16(page_size)?)?;
        let mut page = Self { data };
        page.recompute_checksum()?;
        Ok(page)
    }

    /// Parses and validates a page buffer.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] for truncated buffers, bad headers, overlapping
    /// records, or checksum mismatches.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        validate_page_size(bytes.len())?;
        let page = Self {
            data: bytes.to_vec(),
        };
        page.validate()?;
        Ok(page)
    }

    /// Returns the raw page bytes (including checksum).
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Consumes the page and returns owned bytes after refreshing the checksum.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] if checksum encoding fails.
    pub fn into_bytes(mut self) -> Result<Vec<u8>> {
        self.recompute_checksum()?;
        Ok(self.data)
    }

    /// Page identifier from the header.
    pub fn page_id(&self) -> Result<PageId> {
        Ok(PageId(read_u32(&self.data, OFFSET_PAGE_ID)?))
    }

    /// Page type from the header.
    pub fn page_type(&self) -> Result<PageType> {
        PageType::from_u8(self.data[OFFSET_PAGE_TYPE])
    }

    /// Number of slot directory entries (including deleted slots).
    pub fn slot_count(&self) -> Result<u16> {
        read_u16(&self.data, OFFSET_SLOT_COUNT)
    }

    /// Free space available for a new record that also needs a new slot entry.
    pub fn free_space(&self) -> Result<usize> {
        let lower = usize::from(read_u16(&self.data, OFFSET_LOWER)?);
        let upper = usize::from(read_u16(&self.data, OFFSET_UPPER)?);
        upper
            .checked_sub(lower)
            .ok_or_else(|| Error::Storage("page free-space underflow".to_owned()))
    }

    /// Inserts a record and returns its slot id.
    ///
    /// Reuses a deleted slot when possible; otherwise appends a new slot entry.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the page lacks space or is not a heap page.
    pub fn insert(&mut self, record: &[u8]) -> Result<SlotId> {
        self.ensure_slotted()?;
        if record.len() > u16::MAX as usize {
            return Err(Error::Storage("record length exceeds u16::MAX".to_owned()));
        }

        let reuse = self.find_deleted_slot()?;
        let need_slot = usize::from(reuse.is_none());
        let needed = record
            .len()
            .checked_add(need_slot.checked_mul(SLOT_ENTRY_LEN).unwrap_or(0))
            .ok_or_else(|| Error::Storage("insert size overflow".to_owned()))?;
        if self.free_space()? < needed {
            return Err(Error::Storage("insufficient space on page".to_owned()));
        }

        let slot_id = if let Some(slot) = reuse {
            slot
        } else {
            let count = self.slot_count()?;
            let new_count = count
                .checked_add(1)
                .ok_or_else(|| Error::Storage("slot count overflow".to_owned()))?;
            let new_lower = usize::from(read_u16(&self.data, OFFSET_LOWER)?)
                .checked_add(SLOT_ENTRY_LEN)
                .ok_or_else(|| Error::Storage("lower overflow".to_owned()))?;
            write_u16(&mut self.data, OFFSET_SLOT_COUNT, new_count)?;
            write_u16(&mut self.data, OFFSET_LOWER, usize_as_u16(new_lower)?)?;
            SlotId(count)
        };

        self.write_record_at_slot(slot_id, record)?;
        self.recompute_checksum()?;
        Ok(slot_id)
    }

    /// Reads a live record by slot.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] for missing, deleted, or corrupt slots.
    pub fn get(&self, slot: SlotId) -> Result<&[u8]> {
        self.ensure_slotted()?;
        let (offset, length) = self.slot_entry(slot)?;
        if length == 0 {
            return Err(Error::Storage(format!("slot {} is deleted", slot.0)));
        }
        let start = usize::from(offset);
        let end = start
            .checked_add(usize::from(length))
            .ok_or_else(|| Error::Storage("record end overflow".to_owned()))?;
        self.data
            .get(start..end)
            .ok_or_else(|| Error::Storage("record extends past page end".to_owned()))
    }

    /// Deletes a record, leaving a stable empty slot.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the slot is invalid or already deleted.
    pub fn delete(&mut self, slot: SlotId) -> Result<()> {
        self.ensure_slotted()?;
        let (offset, length) = self.slot_entry(slot)?;
        if length == 0 {
            return Err(Error::Storage(format!(
                "slot {} is already deleted",
                slot.0
            )));
        }
        // Mark deleted; fragmented space is reclaimed by [`SlottedPage::compact`].
        self.write_slot_entry(slot, offset, 0)?;
        let _ = offset;
        self.recompute_checksum()?;
        Ok(())
    }

    /// Updates a record in place when it fits; otherwise relocates within the page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when space is insufficient or the slot is deleted.
    pub fn update(&mut self, slot: SlotId, record: &[u8]) -> Result<()> {
        self.ensure_slotted()?;
        if record.len() > u16::MAX as usize {
            return Err(Error::Storage("record length exceeds u16::MAX".to_owned()));
        }
        let (offset, length) = self.slot_entry(slot)?;
        if length == 0 {
            return Err(Error::Storage(format!(
                "cannot update deleted slot {}",
                slot.0
            )));
        }

        if record.len() <= usize::from(length) {
            let start = usize::from(offset);
            self.data[start..start + record.len()].copy_from_slice(record);
            self.write_slot_entry(slot, offset, usize_as_u16(record.len())?)?;
            self.recompute_checksum()?;
            return Ok(());
        }

        // Larger payload: free the old slot, compact, then rewrite into the same slot index.
        let previous = self.get(slot)?.to_vec();
        self.write_slot_entry(slot, 0, 0)?;
        self.compact()?;
        if self.free_space()? < record.len() {
            self.write_record_at_slot(slot, &previous)?;
            self.recompute_checksum()?;
            return Err(Error::Storage(
                "insufficient space on page for update".to_owned(),
            ));
        }
        self.write_record_at_slot(slot, record)?;
        self.recompute_checksum()?;
        Ok(())
    }

    /// Compacts live records toward the end of the page and rebuilds free space.
    ///
    /// Slot indices are preserved; deleted slots remain as empty entries.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] on overflow or validation failure.
    pub fn compact(&mut self) -> Result<()> {
        self.ensure_slotted()?;
        let page_size = self.data.len();
        let count = self.slot_count()?;
        let mut records: Vec<(SlotId, Vec<u8>)> = Vec::new();
        for idx in 0..count {
            let slot = SlotId(idx);
            let (_, length) = self.slot_entry(slot)?;
            if length > 0 {
                records.push((slot, self.get(slot)?.to_vec()));
            }
        }

        // Reset body.
        write_u16(&mut self.data, OFFSET_LOWER, usize_as_u16(PAGE_HEADER_LEN)?)?;
        write_u16(&mut self.data, OFFSET_UPPER, usize_as_u16(page_size)?)?;
        write_u16(&mut self.data, OFFSET_SLOT_COUNT, count)?;
        let lower = PAGE_HEADER_LEN
            .checked_add(usize::from(count).checked_mul(SLOT_ENTRY_LEN).unwrap_or(0))
            .ok_or_else(|| Error::Storage("compact lower overflow".to_owned()))?;
        write_u16(&mut self.data, OFFSET_LOWER, usize_as_u16(lower)?)?;
        for idx in 0..count {
            self.write_slot_entry(SlotId(idx), 0, 0)?;
        }
        // Clear free/record region.
        for byte in &mut self.data[lower..page_size] {
            *byte = 0;
        }

        for (slot, record) in records {
            self.write_record_at_slot(slot, &record)?;
        }
        self.recompute_checksum()?;
        self.validate()?;
        Ok(())
    }

    /// Validates header fields, slot ranges, and the page checksum.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] describing the first detected inconsistency.
    pub fn validate(&self) -> Result<()> {
        validate_page_size(self.data.len())?;
        let page_type = self.page_type()?;
        if !page_type.is_slotted() {
            return Err(Error::Storage(format!(
                "expected slotted page, found {page_type:?}"
            )));
        }

        let slot_count = self.slot_count()?;
        let lower = usize::from(read_u16(&self.data, OFFSET_LOWER)?);
        let upper = usize::from(read_u16(&self.data, OFFSET_UPPER)?);
        let expected_lower = PAGE_HEADER_LEN
            .checked_add(usize::from(slot_count).saturating_mul(SLOT_ENTRY_LEN))
            .ok_or_else(|| Error::Storage("lower overflow".to_owned()))?;
        if lower != expected_lower {
            return Err(Error::Storage(format!(
                "corrupt page lower={lower}, expected {expected_lower}"
            )));
        }
        if lower > upper || upper > self.data.len() {
            return Err(Error::Storage(format!(
                "corrupt page free-space bounds lower={lower} upper={upper}"
            )));
        }

        let mut occupied: Vec<(usize, usize)> = Vec::new();
        for idx in 0..slot_count {
            let (offset, length) = self.slot_entry(SlotId(idx))?;
            if length == 0 {
                continue;
            }
            let start = usize::from(offset);
            let end = start
                .checked_add(usize::from(length))
                .ok_or_else(|| Error::Storage("slot range overflow".to_owned()))?;
            if start < upper || end > self.data.len() {
                return Err(Error::Storage(format!(
                    "slot {idx} points outside record region ({start}..{end})"
                )));
            }
            for &(o_start, o_end) in &occupied {
                if start < o_end && o_start < end {
                    return Err(Error::Storage(format!("overlapping records at slot {idx}")));
                }
            }
            occupied.push((start, end));
        }

        let expected = self.compute_checksum()?;
        let actual = read_u32(&self.data, OFFSET_CHECKSUM)?;
        if expected != actual {
            return Err(Error::Storage(format!(
                "page checksum mismatch: stored={actual:#010x} computed={expected:#010x}"
            )));
        }
        Ok(())
    }

    fn ensure_slotted(&self) -> Result<()> {
        if !self.page_type()?.is_slotted() {
            return Err(Error::Storage(
                "operation requires a slotted heap or index page".to_owned(),
            ));
        }
        Ok(())
    }

    fn find_deleted_slot(&self) -> Result<Option<SlotId>> {
        for idx in 0..self.slot_count()? {
            let (_, length) = self.slot_entry(SlotId(idx))?;
            if length == 0 {
                return Ok(Some(SlotId(idx)));
            }
        }
        Ok(None)
    }

    fn slot_entry(&self, slot: SlotId) -> Result<(u16, u16)> {
        let count = self.slot_count()?;
        if slot.0 >= count {
            return Err(Error::Storage(format!(
                "slot {} out of range (count {count})",
                slot.0
            )));
        }
        let base = PAGE_HEADER_LEN
            .checked_add(usize::from(slot.0).checked_mul(SLOT_ENTRY_LEN).unwrap_or(0))
            .ok_or_else(|| Error::Storage("slot offset overflow".to_owned()))?;
        let offset = read_u16(&self.data, base)?;
        let length = read_u16(&self.data, base + 2)?;
        Ok((offset, length))
    }

    fn write_slot_entry(&mut self, slot: SlotId, offset: u16, length: u16) -> Result<()> {
        let base = PAGE_HEADER_LEN
            .checked_add(usize::from(slot.0).checked_mul(SLOT_ENTRY_LEN).unwrap_or(0))
            .ok_or_else(|| Error::Storage("slot offset overflow".to_owned()))?;
        write_u16(&mut self.data, base, offset)?;
        write_u16(&mut self.data, base + 2, length)?;
        Ok(())
    }

    fn write_record_at_slot(&mut self, slot: SlotId, record: &[u8]) -> Result<()> {
        let upper = usize::from(read_u16(&self.data, OFFSET_UPPER)?);
        let new_upper = upper
            .checked_sub(record.len())
            .ok_or_else(|| Error::Storage("insufficient space for record".to_owned()))?;
        let lower = usize::from(read_u16(&self.data, OFFSET_LOWER)?);
        if new_upper < lower {
            return Err(Error::Storage("insufficient space on page".to_owned()));
        }
        self.data[new_upper..new_upper + record.len()].copy_from_slice(record);
        write_u16(&mut self.data, OFFSET_UPPER, usize_as_u16(new_upper)?)?;
        self.write_slot_entry(slot, usize_as_u16(new_upper)?, usize_as_u16(record.len())?)?;
        Ok(())
    }

    fn compute_checksum(&self) -> Result<u32> {
        let mut copy = self.data.clone();
        write_u32(&mut copy, OFFSET_CHECKSUM, 0)?;
        Ok(crc32(&copy))
    }

    fn recompute_checksum(&mut self) -> Result<()> {
        let sum = self.compute_checksum()?;
        write_u32(&mut self.data, OFFSET_CHECKSUM, sum)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use chronicle_common::DEFAULT_PAGE_SIZE;

    #[test]
    fn insert_get_delete_round_trip() {
        let mut page = SlottedPage::new_heap(PageId(1), DEFAULT_PAGE_SIZE).unwrap();
        let a = page.insert(b"alpha").unwrap();
        let b = page.insert(b"beta").unwrap();
        assert_eq!(page.get(a).unwrap(), b"alpha");
        assert_eq!(page.get(b).unwrap(), b"beta");
        page.delete(a).unwrap();
        assert!(page.get(a).is_err());
        let c = page.insert(b"gamma").unwrap();
        assert_eq!(c, a, "deleted slot should be reused");
        assert_eq!(page.get(c).unwrap(), b"gamma");
        page.validate().unwrap();
    }

    #[test]
    fn update_and_compact() {
        let mut page = SlottedPage::new_heap(PageId(2), 256).unwrap();
        let slot = page.insert(b"one").unwrap();
        page.update(slot, b"three").unwrap();
        assert_eq!(page.get(slot).unwrap(), b"three");
        page.insert(b"x").unwrap();
        page.delete(slot).unwrap();
        page.compact().unwrap();
        assert!(page.get(slot).is_err());
    }

    #[test]
    fn insufficient_space() {
        let mut page = SlottedPage::new_heap(PageId(3), 64).unwrap();
        let err = page.insert(&[b'a'; 64]).unwrap_err();
        assert!(err.to_string().contains("insufficient space"));
    }

    #[test]
    fn checksum_detects_corruption() {
        let page = SlottedPage::new_heap(PageId(4), DEFAULT_PAGE_SIZE).unwrap();
        let mut bytes = page.into_bytes().unwrap();
        bytes[40] ^= 0xFF;
        let err = SlottedPage::from_bytes(&bytes).unwrap_err();
        assert!(err.to_string().contains("checksum"));
    }

    #[test]
    fn rejects_truncated_page() {
        let err = SlottedPage::from_bytes(&[0_u8; 16]).unwrap_err();
        assert!(err.to_string().contains("too small") || err.to_string().contains("page_size"));
    }

    proptest! {
        #[test]
        fn insert_bytes_round_trip(
            payloads in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..48), 1..6)
        ) {
            // Empty records use length 0, which is the deleted-slot marker.
            let mut page = SlottedPage::new_heap(PageId(7), 256).expect("page");
            let mut slots = Vec::new();
            for payload in &payloads {
                match page.insert(payload) {
                    Ok(slot) => slots.push((slot, payload.clone())),
                    Err(_) => break,
                }
            }
            prop_assume!(!slots.is_empty());
            let bytes = page.clone().into_bytes().expect("bytes");
            let restored = SlottedPage::from_bytes(&bytes).expect("restore");
            for (slot, payload) in &slots {
                prop_assert_eq!(restored.get(*slot).expect("get"), payload.as_slice());
            }
            restored.validate().expect("valid");
        }

        #[test]
        fn checksum_rejects_single_bit_flip(
            payload in prop::collection::vec(any::<u8>(), 1..32),
            bit in 0u8..8
        ) {
            let mut page = SlottedPage::new_heap(PageId(8), 256).expect("page");
            let _ = page.insert(&payload).expect("insert");
            let mut bytes = page.into_bytes().expect("bytes");
            // Flip a payload byte after the header so the page remains structurally readable
            // enough for checksum validation to run.
            let idx = PAGE_HEADER_LEN + 8;
            if idx >= bytes.len() {
                return Ok(());
            }
            bytes[idx] ^= 1 << (bit % 8);
            let err = SlottedPage::from_bytes(&bytes).expect_err("corrupt");
            prop_assert!(err.to_string().contains("checksum"));
        }
    }
}
