//! Disk-backed B+ tree indexes.
//!
//! Implementation begins in Phase 7.

#![forbid(unsafe_code)]

use chronicle_common::Error;

/// Placeholder until indexes are implemented.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-index: Phase 7 pending"
}

/// Reserved hook for future index open.
///
/// # Errors
///
/// Always returns [`Error::NotImplemented`] in Phase 1.
pub fn open_index_placeholder(_name: &str) -> chronicle_common::Result<()> {
    Err(Error::NotImplemented("B+ tree index"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 7"));
    }
}
