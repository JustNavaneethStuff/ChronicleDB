//! Table-level shared / exclusive locks.

use std::collections::HashMap;

use chronicle_common::{Error, Result, TxnId};

/// Lock strength for a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    /// Concurrent readers allowed; writers blocked.
    Shared,
    /// Exclusive access for writers (and conflicting readers).
    Exclusive,
}

#[derive(Debug, Clone)]
struct LockGrant {
    txn: TxnId,
    mode: LockMode,
}

/// Table-granularity lock table.
///
/// Same-transaction re-acquire and Shared→Exclusive upgrade are allowed.
/// Conflicts with *other* transactions return [`Error::Transaction`].
#[derive(Debug, Default)]
pub struct LockManager {
    /// Lowercase table name → granted locks.
    tables: HashMap<String, Vec<LockGrant>>,
}

impl LockManager {
    /// Creates an empty lock table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Acquires `mode` on `table` for `txn`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transaction`] on a conflict with another transaction.
    pub fn acquire(&mut self, txn: TxnId, table: &str, mode: LockMode) -> Result<()> {
        let key = table.to_ascii_lowercase();
        let grants = self.tables.entry(key).or_default();

        if let Some(idx) = grants.iter().position(|g| g.txn == txn) {
            if mode == LockMode::Exclusive && grants[idx].mode == LockMode::Shared {
                let blocked = grants.iter().enumerate().any(|(i, g)| {
                    i != idx && matches!(g.mode, LockMode::Shared | LockMode::Exclusive)
                });
                if blocked {
                    return Err(Error::Transaction(format!(
                        "cannot upgrade lock on table `{table}`: conflicting lock held"
                    )));
                }
                grants[idx].mode = LockMode::Exclusive;
            }
            return Ok(());
        }

        for grant in grants.iter() {
            if grant.txn == txn {
                continue;
            }
            let conflict = match (grant.mode, mode) {
                (LockMode::Exclusive, _) | (_, LockMode::Exclusive) => true,
                (LockMode::Shared, LockMode::Shared) => false,
            };
            if conflict {
                return Err(Error::Transaction(format!(
                    "lock conflict on table `{table}`: {:?} blocked by {:?}",
                    mode, grant.mode
                )));
            }
        }

        grants.push(LockGrant { txn, mode });
        Ok(())
    }

    /// Releases every lock held by `txn`.
    pub fn release_all(&mut self, txn: TxnId) {
        self.tables.retain(|_, grants| {
            grants.retain(|g| g.txn != txn);
            !grants.is_empty()
        });
    }

    /// Returns true when `txn` currently holds any lock.
    #[must_use]
    pub fn holds_any(&self, txn: TxnId) -> bool {
        self.tables
            .values()
            .any(|grants| grants.iter().any(|g| g.txn == txn))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_locks_compatible() {
        let mut lm = LockManager::new();
        lm.acquire(TxnId(1), "t", LockMode::Shared).unwrap();
        lm.acquire(TxnId(2), "t", LockMode::Shared).unwrap();
    }

    #[test]
    fn exclusive_conflicts_with_shared() {
        let mut lm = LockManager::new();
        lm.acquire(TxnId(1), "t", LockMode::Shared).unwrap();
        let err = lm
            .acquire(TxnId(2), "t", LockMode::Exclusive)
            .expect_err("conflict");
        assert!(matches!(err, Error::Transaction(_)));
    }

    #[test]
    fn same_txn_upgrade_shared_to_exclusive() {
        let mut lm = LockManager::new();
        lm.acquire(TxnId(1), "t", LockMode::Shared).unwrap();
        lm.acquire(TxnId(1), "t", LockMode::Exclusive).unwrap();
        lm.release_all(TxnId(1));
        assert!(!lm.holds_any(TxnId(1)));
    }
}
