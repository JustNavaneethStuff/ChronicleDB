//! Single-connection transaction state and lock orchestration.

use chronicle_common::{Error, Result, TxnId};

use crate::lock::{LockManager, LockMode};

/// Manages the active transaction (if any) and the lock table.
///
/// Phase 9 supports one open transaction per [`TransactionManager`] (embedded
/// single-connection model). Lock conflicts are still enforced so multi-txn
/// scenarios can be tested and later wired to concurrent connections.
#[derive(Debug, Default)]
pub struct TransactionManager {
    next_txn_id: u64,
    active: Option<TxnId>,
    locks: LockManager,
}

impl TransactionManager {
    /// Creates a manager with no active transaction.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active transaction id, if any.
    #[must_use]
    pub fn active_id(&self) -> Option<TxnId> {
        self.active
    }

    /// Returns true when an explicit or internal transaction is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    /// Starts a new transaction.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transaction`] when a transaction is already open.
    pub fn begin(&mut self) -> Result<TxnId> {
        if self.active.is_some() {
            return Err(Error::Transaction(
                "a transaction is already in progress".to_owned(),
            ));
        }
        let id = TxnId(self.next_txn_id.saturating_add(1));
        self.next_txn_id = id.0;
        self.active = Some(id);
        Ok(id)
    }

    /// Ensures a transaction is open, starting an autocommit txn if needed.
    ///
    /// Returns `(txn_id, started_here)` where `started_here` means the caller
    /// should commit/rollback this unit of work automatically.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::begin`] errors.
    pub fn ensure_open(&mut self) -> Result<(TxnId, bool)> {
        if let Some(id) = self.active {
            Ok((id, false))
        } else {
            Ok((self.begin()?, true))
        }
    }

    /// Acquires a table lock for the active transaction.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transaction`] when no transaction is open or on conflict.
    pub fn lock_table(&mut self, table: &str, mode: LockMode) -> Result<()> {
        let txn = self.active.ok_or_else(|| {
            Error::Transaction("no active transaction for lock acquisition".to_owned())
        })?;
        self.locks.acquire(txn, table, mode)
    }

    /// Commits the active transaction and releases its locks.
    ///
    /// Durability (buffer sync) is the caller's responsibility.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transaction`] when no transaction is open.
    pub fn commit(&mut self) -> Result<TxnId> {
        let txn = self
            .active
            .take()
            .ok_or_else(|| Error::Transaction("no transaction in progress".to_owned()))?;
        self.locks.release_all(txn);
        Ok(txn)
    }

    /// Aborts the active transaction and releases its locks.
    ///
    /// Page/catalog undo is the caller's responsibility.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transaction`] when no transaction is open.
    pub fn rollback(&mut self) -> Result<TxnId> {
        let txn = self
            .active
            .take()
            .ok_or_else(|| Error::Transaction("no transaction in progress".to_owned()))?;
        self.locks.release_all(txn);
        Ok(txn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_commit_cycle() {
        let mut tm = TransactionManager::new();
        let id = tm.begin().unwrap();
        assert_eq!(tm.active_id(), Some(id));
        tm.lock_table("users", LockMode::Exclusive).unwrap();
        tm.commit().unwrap();
        assert!(!tm.is_open());
    }

    #[test]
    fn rejects_nested_begin() {
        let mut tm = TransactionManager::new();
        tm.begin().unwrap();
        let err = tm.begin().expect_err("nested");
        assert!(matches!(err, Error::Transaction(_)));
    }
}
