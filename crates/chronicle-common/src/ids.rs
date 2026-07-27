//! Stable identifier newtypes used across ChronicleDB.
//!
//! Internal code should prefer these IDs over string names so renames and
//! catalog evolution do not break storage references.

use std::fmt;

/// Default on-disk page size in bytes.
pub const DEFAULT_PAGE_SIZE: usize = 4096;

/// Opaque database identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct DatabaseId(pub u64);

/// Opaque table identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TableId(pub u64);

/// Opaque column identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ColumnId(pub u64);

/// Opaque index identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct IndexId(pub u64);

/// Page number within a database file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct PageId(pub u32);

/// Slot number within a slotted page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct SlotId(pub u16);

/// Transaction identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TxnId(pub u64);

/// Log sequence number for write-ahead logging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Lsn(pub u64);

/// Stable record identifier: page plus slot within that page.
///
/// Deleted slots remain reserved until page compaction; movers must update
/// indexes that reference the old [`RecordId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordId {
    /// Page containing the record.
    pub page_id: PageId,
    /// Slot within the page.
    pub slot_id: SlotId,
}

impl RecordId {
    /// Creates a new record identifier.
    #[must_use]
    pub const fn new(page_id: PageId, slot_id: SlotId) -> Self {
        Self { page_id, slot_id }
    }
}

macro_rules! impl_id_display {
    ($ty:ty, $label:literal, $inner:ty) => {
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", $label, self.0)
            }
        }

        impl From<$inner> for $ty {
            fn from(value: $inner) -> Self {
                Self(value)
            }
        }

        impl From<$ty> for $inner {
            fn from(value: $ty) -> Self {
                value.0
            }
        }
    };
}

impl_id_display!(DatabaseId, "DatabaseId", u64);
impl_id_display!(TableId, "TableId", u64);
impl_id_display!(ColumnId, "ColumnId", u64);
impl_id_display!(IndexId, "IndexId", u64);
impl_id_display!(PageId, "PageId", u32);
impl_id_display!(SlotId, "SlotId", u16);
impl_id_display!(TxnId, "TxnId", u64);
impl_id_display!(Lsn, "Lsn", u64);

impl fmt::Display for RecordId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RecordId({}, {})", self.page_id.0, self.slot_id.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_id_display_and_equality() {
        let a = RecordId::new(PageId(1), SlotId(2));
        let b = RecordId::new(PageId(1), SlotId(2));
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "RecordId(1, 2)");
    }

    #[test]
    fn default_page_size_is_4kib() {
        assert_eq!(DEFAULT_PAGE_SIZE, 4096);
    }
}
