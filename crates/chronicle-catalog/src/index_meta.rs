//! Index metadata attached to a table.

use chronicle_common::{IndexId, PageId};

/// Persistent descriptor for a single-column B+ tree index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableIndex {
    /// Stable index identifier.
    pub id: IndexId,
    /// Case-preserved index name.
    pub name: String,
    /// Column index within the parent table.
    pub column_index: usize,
    /// Whether duplicate keys are rejected.
    pub unique: bool,
    /// B+ tree root page.
    pub root: PageId,
}
