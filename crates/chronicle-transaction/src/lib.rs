//! Transactions, table-level locking, write-ahead logging, and recovery.
//!
//! Phase 9 added `BEGIN` / `COMMIT` / `ROLLBACK` and locks. Phase 10 adds an
//! append-only WAL with log-before-data commit flush and redo recovery.

#![forbid(unsafe_code)]

mod lock;
mod manager;
mod recovery;
mod wal;

pub use lock::{LockManager, LockMode};
pub use manager::TransactionManager;
pub use recovery::{recover, RecoveryStats};
pub use wal::{
    wal_path_for, Wal, WalRecord, WalRecordKind, WAL_HEADER_LEN, WAL_MAGIC, WAL_VERSION,
};

use chronicle_common::{Error, Result};
use chronicle_storage::BufferPool;

/// Status string for diagnostics and tests.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-transaction: Phase 10 WAL and recovery"
}

/// Commits the active transaction with WAL durability.
///
/// Protocol: log dirty page images → log commit → `fsync` WAL → flush data →
/// store checkpoint LSN → truncate WAL.
///
/// When `crash_after_wal` is true, stops after the WAL sync (crash simulation).
///
/// # Errors
///
/// Returns transaction or storage errors.
pub fn durable_commit(
    pool: &mut BufferPool,
    txns: &mut TransactionManager,
    wal: &mut Wal,
    crash_after_wal: bool,
) -> Result<()> {
    let txn_id = txns
        .active_id()
        .ok_or_else(|| Error::Transaction("no transaction in progress".to_owned()))?;

    let pages = pool.dirty_page_images()?;
    for (page_id, bytes) in &pages {
        wal.log_page_image(txn_id, *page_id, bytes)?;
    }
    let commit_lsn = wal.log_commit(txn_id)?;
    wal.sync()?;

    if crash_after_wal {
        // Commit point reached; leave dirty pages unsynced for crash tests.
        txns.commit()?;
        return Ok(());
    }

    pool.sync()?;
    pool.set_checkpoint_lsn(commit_lsn)?;
    pool.sync()?;
    wal.truncate()?;
    pool.end_transaction_work();
    txns.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 10"));
    }
}
