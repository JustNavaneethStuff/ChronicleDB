//! Crash recovery by redoing committed WAL page images.

use std::collections::HashMap;

use chronicle_common::{Error, Lsn, PageId, Result, TxnId};
use chronicle_storage::{FileManager, SlottedPage};

use crate::wal::{Wal, WalRecord};

/// Result of running recovery against a data file + WAL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryStats {
    /// Number of committed transactions redone.
    pub committed_txns: u64,
    /// Number of page images applied.
    pub pages_redone: u64,
    /// Highest commit LSN applied, if any.
    pub last_commit_lsn: Option<Lsn>,
}

/// Replays committed WAL records into `file`, then checkpoints/truncates the WAL.
///
/// Uncommitted page images (no matching [`WalRecord::Commit`]) are ignored.
/// Full-page redo is idempotent.
///
/// # Errors
///
/// Returns WAL decode, page validation, or I/O errors.
pub fn recover(file: &mut FileManager, wal: &mut Wal) -> Result<RecoveryStats> {
    let records = wal.read_records()?;
    let mut pending: HashMap<TxnId, Vec<(PageId, Vec<u8>)>> = HashMap::new();
    let mut stats = RecoveryStats {
        committed_txns: 0,
        pages_redone: 0,
        last_commit_lsn: None,
    };

    for record in records {
        match record {
            WalRecord::PageImage {
                txn_id,
                page_id,
                bytes,
                ..
            } => {
                pending.entry(txn_id).or_default().push((page_id, bytes));
            }
            WalRecord::Commit { lsn, txn_id } => {
                let pages = pending.remove(&txn_id).unwrap_or_default();
                for (page_id, bytes) in pages {
                    apply_page_image(file, page_id, &bytes)?;
                    stats.pages_redone = stats.pages_redone.saturating_add(1);
                }
                stats.committed_txns = stats.committed_txns.saturating_add(1);
                stats.last_commit_lsn = Some(lsn);
            }
        }
    }

    if stats.committed_txns > 0 {
        file.sync()?;
        if let Some(lsn) = stats.last_commit_lsn {
            file.set_checkpoint_lsn(lsn)?;
            file.sync()?;
        }
        wal.truncate()?;
    } else if !pending.is_empty() {
        // Discard uncommitted tail so the next open starts clean.
        wal.truncate()?;
    }

    Ok(stats)
}

fn apply_page_image(file: &mut FileManager, page_id: PageId, bytes: &[u8]) -> Result<()> {
    if bytes.len() != file.page_size() {
        return Err(Error::Transaction(format!(
            "WAL page image size {} does not match database page_size {}",
            bytes.len(),
            file.page_size()
        )));
    }
    let page = SlottedPage::from_bytes(bytes)?;
    if page.page_id()? != page_id {
        return Err(Error::Transaction(format!(
            "WAL page image id mismatch: record {} vs bytes {}",
            page_id.0,
            page.page_id()?.0
        )));
    }
    file.install_page_image(page_id, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chronicle_storage::FileManager;
    use tempfile::TempDir;

    use super::*;
    use crate::wal::Wal;

    #[test]
    fn redo_committed_page_not_yet_in_data_file() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("db.cdb");
        let wal_path = dir.path().join("db.cdb.wal");

        let page_id;
        let new_bytes;
        {
            let mut fm = FileManager::create(&db_path, 256).unwrap();
            page_id = fm.allocate_heap_page().unwrap();
            let mut page = fm.read_heap_page(page_id).unwrap();
            page.insert(b"old").unwrap();
            fm.write_heap_page(&page).unwrap();
            fm.sync().unwrap();

            let mut fresh = SlottedPage::new_heap(page_id, 256).unwrap();
            fresh.insert(b"new-data").unwrap();
            new_bytes = fresh.into_bytes().unwrap();
        }

        {
            let mut wal = Wal::create(&wal_path).unwrap();
            wal.log_page_image(TxnId(1), page_id, &new_bytes).unwrap();
            wal.log_commit(TxnId(1)).unwrap();
            wal.sync().unwrap();
        }

        {
            let mut fm = FileManager::open(&db_path).unwrap();
            let page = fm.read_heap_page(page_id).unwrap();
            assert_eq!(page.get(chronicle_common::SlotId(0)).unwrap(), b"old");

            let mut wal = Wal::open(&wal_path).unwrap();
            let stats = recover(&mut fm, &mut wal).unwrap();
            assert_eq!(stats.committed_txns, 1);
            assert_eq!(stats.pages_redone, 1);

            let page = fm.read_heap_page(page_id).unwrap();
            assert_eq!(page.get(chronicle_common::SlotId(0)).unwrap(), b"new-data");
        }
    }

    #[test]
    fn ignores_uncommitted_page_images() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("db.cdb");
        let wal_path = dir.path().join("db.cdb.wal");

        let page_id;
        let new_bytes;
        {
            let mut fm = FileManager::create(&db_path, 256).unwrap();
            page_id = fm.allocate_heap_page().unwrap();
            let mut page = fm.read_heap_page(page_id).unwrap();
            page.insert(b"stable").unwrap();
            fm.write_heap_page(&page).unwrap();
            fm.sync().unwrap();

            let mut fresh = SlottedPage::new_heap(page_id, 256).unwrap();
            fresh.insert(b"lost").unwrap();
            new_bytes = fresh.into_bytes().unwrap();
        }

        {
            let mut wal = Wal::create(&wal_path).unwrap();
            wal.log_page_image(TxnId(9), page_id, &new_bytes).unwrap();
            wal.sync().unwrap();
        }

        let mut fm = FileManager::open(&db_path).unwrap();
        let mut wal = Wal::open(&wal_path).unwrap();
        let stats = recover(&mut fm, &mut wal).unwrap();
        assert_eq!(stats.committed_txns, 0);
        let page = fm.read_heap_page(page_id).unwrap();
        assert_eq!(page.get(chronicle_common::SlotId(0)).unwrap(), b"stable");
    }
}
