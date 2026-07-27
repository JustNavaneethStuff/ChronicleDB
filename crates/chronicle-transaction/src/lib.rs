//! Transactions, locking, write-ahead logging, and recovery.
//!
//! Implementation begins in Phases 9–10.

#![forbid(unsafe_code)]

use chronicle_common::Error;

/// Placeholder until transactions are implemented.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-transaction: Phase 9 pending"
}

/// Reserved hook for future transaction begin.
///
/// # Errors
///
/// Always returns [`Error::NotImplemented`] in Phase 1.
pub fn begin_placeholder() -> chronicle_common::Result<()> {
    Err(Error::NotImplemented("transactions"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 9"));
    }
}
