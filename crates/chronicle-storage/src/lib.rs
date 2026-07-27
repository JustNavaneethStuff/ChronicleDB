//! Page-based storage, file manager, and buffer pool.
//!
//! Implementation begins in Phase 4.

#![forbid(unsafe_code)]

use chronicle_common::{Error, DEFAULT_PAGE_SIZE};

/// Placeholder until the storage engine is implemented.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-storage: Phase 4 pending"
}

/// Returns the default page size used by ChronicleDB.
#[must_use]
pub const fn default_page_size() -> usize {
    DEFAULT_PAGE_SIZE
}

/// Reserved hook for future storage open.
///
/// # Errors
///
/// Always returns [`Error::NotImplemented`] in Phase 1.
pub fn open_placeholder(_path: &str) -> chronicle_common::Result<()> {
    Err(Error::NotImplemented("page storage"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_page_size_matches_common() {
        assert_eq!(default_page_size(), 4096);
    }
}
