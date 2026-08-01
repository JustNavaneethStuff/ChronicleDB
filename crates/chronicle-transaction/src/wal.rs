//! Append-only write-ahead log.
//!
//! Commit protocol (Phase 10):
//! 1. Append [`WalRecordKind::PageImage`] for every dirty page
//! 2. Append [`WalRecordKind::Commit`]
//! 3. `fsync` the WAL (commit point)
//! 4. Flush data pages (caller)
//! 5. Truncate the WAL after a durable checkpoint

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use chronicle_common::{Error, Lsn, PageId, Result, TxnId};
use chronicle_storage::crc32;

/// On-disk WAL magic: `CWAL`.
pub const WAL_MAGIC: [u8; 4] = *b"CWAL";

/// WAL format version.
pub const WAL_VERSION: u16 = 1;

/// Byte length of the WAL file header.
pub const WAL_HEADER_LEN: usize = 8;

/// WAL record kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WalRecordKind {
    /// Full page image for redo.
    PageImage = 1,
    /// Transaction commit marker.
    Commit = 2,
}

impl WalRecordKind {
    fn from_u8(value: u8) -> Result<Self> {
        match value {
            1 => Ok(Self::PageImage),
            2 => Ok(Self::Commit),
            other => Err(Error::Transaction(format!(
                "unknown WAL record kind {other}"
            ))),
        }
    }
}

/// A decoded WAL record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalRecord {
    /// Full page image.
    PageImage {
        /// Log sequence number.
        lsn: Lsn,
        /// Owning transaction.
        txn_id: TxnId,
        /// Target page.
        page_id: PageId,
        /// Full page bytes.
        bytes: Vec<u8>,
    },
    /// Commit marker.
    Commit {
        /// Log sequence number.
        lsn: Lsn,
        /// Committed transaction.
        txn_id: TxnId,
    },
}

/// Append-only WAL file next to a database.
#[derive(Debug)]
pub struct Wal {
    path: PathBuf,
    file: File,
    next_lsn: u64,
    /// When false, [`Self::sync`] is a no-op (tests only).
    sync_enabled: bool,
}

impl Wal {
    /// Creates an empty WAL at `path`.
    ///
    /// # Errors
    ///
    /// Returns I/O errors when the file cannot be created.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|source| Error::io(&path, source))?;
            }
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .map_err(|source| Error::io(&path, source))?;
        write_header(&mut file, &path)?;
        file.sync_all().map_err(|source| Error::io(&path, source))?;
        Ok(Self {
            path,
            file,
            next_lsn: 1,
            sync_enabled: true,
        })
    }

    /// Opens an existing WAL, or creates it when missing.
    ///
    /// # Errors
    ///
    /// Returns I/O or format errors.
    pub fn open_or_create(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if path.exists() {
            Self::open(&path)
        } else {
            Self::create(&path)
        }
    }

    /// Opens an existing WAL and scans to find the next LSN.
    ///
    /// # Errors
    ///
    /// Returns I/O or format errors.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|source| Error::io(&path, source))?;
        validate_header(&mut file, &path)?;
        let records = read_all_records(&mut file, &path)?;
        let next_lsn = records
            .iter()
            .map(|r| match r {
                WalRecord::PageImage { lsn, .. } | WalRecord::Commit { lsn, .. } => lsn.0,
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        file.seek(SeekFrom::End(0))
            .map_err(|source| Error::io(&path, source))?;
        Ok(Self {
            path,
            file,
            next_lsn,
            sync_enabled: true,
        })
    }

    /// Returns the WAL file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Enables or disables `fsync` (used by crash-simulation tests).
    pub fn set_sync_enabled(&mut self, enabled: bool) {
        self.sync_enabled = enabled;
    }

    /// Appends a full-page image record.
    ///
    /// # Errors
    ///
    /// Returns I/O errors.
    pub fn log_page_image(&mut self, txn_id: TxnId, page_id: PageId, bytes: &[u8]) -> Result<Lsn> {
        let lsn = Lsn(self.next_lsn);
        self.next_lsn = self.next_lsn.saturating_add(1);
        let mut payload = Vec::with_capacity(1 + 8 + 8 + 4 + 4 + bytes.len());
        payload.push(WalRecordKind::PageImage as u8);
        payload.extend_from_slice(&lsn.0.to_le_bytes());
        payload.extend_from_slice(&txn_id.0.to_le_bytes());
        payload.extend_from_slice(&page_id.0.to_le_bytes());
        let page_len = u32::try_from(bytes.len())
            .map_err(|_| Error::Transaction("page image too large for WAL".to_owned()))?;
        payload.extend_from_slice(&page_len.to_le_bytes());
        payload.extend_from_slice(bytes);
        self.append_framed(&payload)?;
        Ok(lsn)
    }

    /// Appends a commit record.
    ///
    /// # Errors
    ///
    /// Returns I/O errors.
    pub fn log_commit(&mut self, txn_id: TxnId) -> Result<Lsn> {
        let lsn = Lsn(self.next_lsn);
        self.next_lsn = self.next_lsn.saturating_add(1);
        let mut payload = Vec::with_capacity(1 + 8 + 8);
        payload.push(WalRecordKind::Commit as u8);
        payload.extend_from_slice(&lsn.0.to_le_bytes());
        payload.extend_from_slice(&txn_id.0.to_le_bytes());
        self.append_framed(&payload)?;
        Ok(lsn)
    }

    /// Flushes WAL data to stable storage.
    ///
    /// # Errors
    ///
    /// Returns I/O errors when sync is enabled.
    pub fn sync(&mut self) -> Result<()> {
        if self.sync_enabled {
            self.file
                .sync_all()
                .map_err(|source| Error::io(&self.path, source))?;
        }
        Ok(())
    }

    /// Reads every record currently in the WAL.
    ///
    /// # Errors
    ///
    /// Returns I/O or corruption errors.
    pub fn read_records(&mut self) -> Result<Vec<WalRecord>> {
        read_all_records(&mut self.file, &self.path)
    }

    /// Truncates the WAL to an empty log (header only) after a checkpoint.
    ///
    /// # Errors
    ///
    /// Returns I/O errors.
    pub fn truncate(&mut self) -> Result<()> {
        self.file
            .set_len(0)
            .map_err(|source| Error::io(&self.path, source))?;
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|source| Error::io(&self.path, source))?;
        write_header(&mut self.file, &self.path)?;
        self.next_lsn = 1;
        self.sync()?;
        Ok(())
    }

    fn append_framed(&mut self, payload: &[u8]) -> Result<()> {
        let len = u32::try_from(payload.len())
            .map_err(|_| Error::Transaction("WAL record too large".to_owned()))?;
        let checksum = crc32(payload);
        self.file
            .seek(SeekFrom::End(0))
            .map_err(|source| Error::io(&self.path, source))?;
        self.file
            .write_all(&len.to_le_bytes())
            .map_err(|source| Error::io(&self.path, source))?;
        self.file
            .write_all(&checksum.to_le_bytes())
            .map_err(|source| Error::io(&self.path, source))?;
        self.file
            .write_all(payload)
            .map_err(|source| Error::io(&self.path, source))?;
        Ok(())
    }
}

/// Default WAL path beside a database file (`foo.cdb` → `foo.cdb.wal`).
#[must_use]
pub fn wal_path_for(db_path: &Path) -> PathBuf {
    let mut path = db_path.as_os_str().to_owned();
    path.push(".wal");
    PathBuf::from(path)
}

fn write_header(file: &mut File, path: &Path) -> Result<()> {
    let mut header = [0_u8; WAL_HEADER_LEN];
    header[0..4].copy_from_slice(&WAL_MAGIC);
    header[4..6].copy_from_slice(&WAL_VERSION.to_le_bytes());
    file.write_all(&header)
        .map_err(|source| Error::io(path, source))?;
    Ok(())
}

fn validate_header(file: &mut File, path: &Path) -> Result<()> {
    file.seek(SeekFrom::Start(0))
        .map_err(|source| Error::io(path, source))?;
    let mut header = [0_u8; WAL_HEADER_LEN];
    match file.read_exact(&mut header) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(Error::Transaction(format!(
                "WAL file truncated: {}",
                path.display()
            )));
        }
        Err(err) => return Err(Error::io(path, err)),
    }
    if header[0..4] != WAL_MAGIC {
        return Err(Error::Transaction(format!(
            "invalid WAL magic in {}",
            path.display()
        )));
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version != WAL_VERSION {
        return Err(Error::Transaction(format!(
            "unsupported WAL version {version}"
        )));
    }
    Ok(())
}

fn read_all_records(file: &mut File, path: &Path) -> Result<Vec<WalRecord>> {
    validate_header(file, path)?;
    let mut records = Vec::new();
    loop {
        let mut len_buf = [0_u8; 4];
        match file.read_exact(&mut len_buf) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(Error::io(path, err)),
        }
        let len = usize::try_from(u32::from_le_bytes(len_buf))
            .map_err(|_| Error::Transaction("WAL record length overflow".to_owned()))?;
        let mut crc_buf = [0_u8; 4];
        file.read_exact(&mut crc_buf)
            .map_err(|source| Error::io(path, source))?;
        let stored = u32::from_le_bytes(crc_buf);
        let mut payload = vec![0_u8; len];
        match file.read_exact(&mut payload) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                // Torn record at the end of the file — ignore for recovery.
                break;
            }
            Err(err) => return Err(Error::io(path, err)),
        }
        let computed = crc32(&payload);
        if stored != computed {
            return Err(Error::Transaction(format!(
                "WAL checksum mismatch: stored={stored:#010x} computed={computed:#010x}"
            )));
        }
        records.push(decode_payload(&payload)?);
    }
    Ok(records)
}

fn decode_payload(payload: &[u8]) -> Result<WalRecord> {
    if payload.is_empty() {
        return Err(Error::Transaction("empty WAL payload".to_owned()));
    }
    let kind = WalRecordKind::from_u8(payload[0])?;
    match kind {
        WalRecordKind::PageImage => {
            if payload.len() < 1 + 8 + 8 + 4 + 4 {
                return Err(Error::Transaction(
                    "truncated WAL page image header".to_owned(),
                ));
            }
            let lsn = Lsn(u64::from_le_bytes(payload[1..9].try_into().unwrap()));
            let txn_id = TxnId(u64::from_le_bytes(payload[9..17].try_into().unwrap()));
            let page_id = PageId(u32::from_le_bytes(payload[17..21].try_into().unwrap()));
            let page_len = u32::from_le_bytes(payload[21..25].try_into().unwrap()) as usize;
            let bytes = payload
                .get(25..25 + page_len)
                .ok_or_else(|| Error::Transaction("truncated WAL page image body".to_owned()))?
                .to_vec();
            Ok(WalRecord::PageImage {
                lsn,
                txn_id,
                page_id,
                bytes,
            })
        }
        WalRecordKind::Commit => {
            if payload.len() < 1 + 8 + 8 {
                return Err(Error::Transaction("truncated WAL commit record".to_owned()));
            }
            let lsn = Lsn(u64::from_le_bytes(payload[1..9].try_into().unwrap()));
            let txn_id = TxnId(u64::from_le_bytes(payload[9..17].try_into().unwrap()));
            Ok(WalRecord::Commit { lsn, txn_id })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn round_trip_page_image_and_commit() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("t.wal");
        let mut wal = Wal::create(&path).unwrap();
        let page = vec![7_u8; 256];
        wal.log_page_image(TxnId(1), PageId(3), &page).unwrap();
        wal.log_commit(TxnId(1)).unwrap();
        wal.sync().unwrap();
        drop(wal);

        let mut wal = Wal::open(&path).unwrap();
        let records = wal.read_records().unwrap();
        assert_eq!(records.len(), 2);
        match &records[0] {
            WalRecord::PageImage {
                txn_id,
                page_id,
                bytes,
                ..
            } => {
                assert_eq!(*txn_id, TxnId(1));
                assert_eq!(*page_id, PageId(3));
                assert_eq!(bytes, &page);
            }
            WalRecord::Commit { .. } => panic!("expected page image"),
        }
        assert!(matches!(
            records[1],
            WalRecord::Commit {
                txn_id: TxnId(1),
                ..
            }
        ));
    }
}
