//! On-disk page header constants and types.

use chronicle_common::{Error, PageId, Result, DEFAULT_PAGE_SIZE};

/// Byte length of the fixed page header.
pub const PAGE_HEADER_LEN: usize = 16;

/// Byte length of one slot directory entry.
pub const SLOT_ENTRY_LEN: usize = 4;

/// Magic value stored in the database file header: `CNDB`.
pub const FILE_MAGIC: [u8; 4] = *b"CNDB";

/// Current on-disk format version.
pub const FORMAT_VERSION: u16 = 1;

/// Byte length of the database file header (lives in page 0).
pub const FILE_HEADER_LEN: usize = 32;

/// Page type discriminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PageType {
    /// Meta / free-list page (page 0).
    Meta = 1,
    /// Heap (slotted) data page.
    Heap = 2,
    /// Page on the free list.
    Free = 3,
    /// B+ tree leaf page (slotted entries).
    IndexLeaf = 4,
    /// B+ tree internal page (slotted entries).
    IndexInternal = 5,
}

impl PageType {
    /// Parses a page type byte.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] for unknown values.
    pub fn from_u8(value: u8) -> Result<Self> {
        match value {
            1 => Ok(Self::Meta),
            2 => Ok(Self::Heap),
            3 => Ok(Self::Free),
            4 => Ok(Self::IndexLeaf),
            5 => Ok(Self::IndexInternal),
            other => Err(Error::Storage(format!("unknown page type {other}"))),
        }
    }

    /// Returns true for heap or index pages that use the slotted layout.
    #[must_use]
    pub const fn is_slotted(self) -> bool {
        matches!(self, Self::Heap | Self::IndexLeaf | Self::IndexInternal)
    }
}

/// Validates a configured page size.
///
/// # Errors
///
/// Returns [`Error::Storage`] when the size is not usable for slotted pages.
pub fn validate_page_size(page_size: usize) -> Result<()> {
    if page_size < PAGE_HEADER_LEN + SLOT_ENTRY_LEN + 8 {
        return Err(Error::Storage(format!(
            "page_size {page_size} is too small (minimum {})",
            PAGE_HEADER_LEN + SLOT_ENTRY_LEN + 8
        )));
    }
    if page_size > u16::MAX as usize {
        return Err(Error::Storage(format!(
            "page_size {page_size} exceeds u16 offset range"
        )));
    }
    if !page_size.is_power_of_two() {
        return Err(Error::Storage(format!(
            "page_size {page_size} must be a power of two"
        )));
    }
    Ok(())
}

/// Returns the default page size.
#[must_use]
pub const fn default_page_size() -> usize {
    DEFAULT_PAGE_SIZE
}

/// Decodes a little-endian `u16`.
pub fn read_u16(buf: &[u8], offset: usize) -> Result<u16> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| Error::Storage("u16 offset overflow".to_owned()))?;
    let bytes = buf
        .get(offset..end)
        .ok_or_else(|| Error::Storage("u16 read past end of buffer".to_owned()))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Encodes a little-endian `u16`.
pub fn write_u16(buf: &mut [u8], offset: usize, value: u16) -> Result<()> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| Error::Storage("u16 offset overflow".to_owned()))?;
    let dest = buf
        .get_mut(offset..end)
        .ok_or_else(|| Error::Storage("u16 write past end of buffer".to_owned()))?;
    dest.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

/// Decodes a little-endian `u32`.
pub fn read_u32(buf: &[u8], offset: usize) -> Result<u32> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| Error::Storage("u32 offset overflow".to_owned()))?;
    let bytes = buf
        .get(offset..end)
        .ok_or_else(|| Error::Storage("u32 read past end of buffer".to_owned()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Encodes a little-endian `u32`.
pub fn write_u32(buf: &mut [u8], offset: usize, value: u32) -> Result<()> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| Error::Storage("u32 offset overflow".to_owned()))?;
    let dest = buf
        .get_mut(offset..end)
        .ok_or_else(|| Error::Storage("u32 write past end of buffer".to_owned()))?;
    dest.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

/// Helper to convert [`PageId`] to `u32`.
#[must_use]
pub const fn page_id_raw(page_id: PageId) -> u32 {
    page_id.0
}

/// Converts a `usize` into a page offset stored as `u16`.
///
/// # Errors
///
/// Returns [`Error::Storage`] when the value does not fit in `u16`.
pub fn usize_as_u16(value: usize) -> Result<u16> {
    u16::try_from(value)
        .map_err(|_| Error::Storage(format!("value {value} exceeds u16 page-offset range")))
}
