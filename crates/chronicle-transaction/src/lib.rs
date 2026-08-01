//! Transactions and table-level locking for ChronicleDB.
//!
//! Phase 9 adds `BEGIN` / `COMMIT` / `ROLLBACK` and a lock manager. Write-ahead
//! logging and crash recovery arrive in Phase 10 — do not claim full ACID yet.

#![forbid(unsafe_code)]

mod lock;
mod manager;

pub use lock::{LockManager, LockMode};
pub use manager::TransactionManager;

/// Status string for diagnostics and tests.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-transaction: Phase 9 transactions and table locks"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 9"));
    }
}
