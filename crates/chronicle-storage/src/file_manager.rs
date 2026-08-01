//! Database file manager: create, open, allocate, read, write, and sync pages.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use chronicle_common::{Error, Lsn, PageId, Result};

use crate::checksum::crc32;
use crate::page::{
    default_page_size, page_id_raw, read_u16, read_u32, validate_page_size, write_u16, write_u32,
    FILE_HEADER_LEN, FILE_MAGIC, FORMAT_VERSION,
};
use crate::slotted::SlottedPage;

const META_PAGE_ID: PageId = PageId(0);

const OFF_MAGIC: usize = 0;
const OFF_VERSION: usize = 4;
const OFF_PAGE_SIZE: usize = 8;
const OFF_PAGE_COUNT: usize = 12;
const OFF_FREE_HEAD: usize = 16;
const OFF_CATALOG_ROOT: usize = 20;
const OFF_CHECKSUM: usize = 28;
/// Checkpoint LSN lives in the meta page tail (outside the checksummed header).
const OFF_CHECKPOINT_LSN: usize = 32;

/// Manages a ChronicleDB data file on disk.
#[derive(Debug)]
pub struct FileManager {
    path: PathBuf,
    file: File,
    page_size: usize,
    page_count: u32,
    free_head: u32,
    catalog_root: u32,
    checkpoint_lsn: u64,
}

impl FileManager {
    /// Creates a new database file with a meta page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] / [`Error::Storage`] on failure.
    pub fn create(path: impl AsRef<Path>, page_size: usize) -> Result<Self> {
        validate_page_size(page_size)?;
        let path = path.as_ref().to_path_buf();
        if path.exists() {
            return Err(Error::Storage(format!(
                "database file already exists: {}",
                path.display()
            )));
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|source| Error::io(&path, source))?;
            }
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|source| Error::io(&path, source))?;

        let mut mgr = Self {
            path,
            file,
            page_size,
            page_count: 1,
            free_head: 0,
            catalog_root: 0,
            checkpoint_lsn: 0,
        };
        mgr.write_meta()?;
        mgr.sync()?;
        Ok(mgr)
    }

    /// Opens an existing database file and validates the header.
    ///
    /// # Errors
    ///
    /// Returns errors for missing files, bad magic/version, truncated files, or
    /// checksum failures.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|source| Error::io(&path, source))?;

        let file_len = file
            .metadata()
            .map_err(|source| Error::io(&path, source))?
            .len();
        if file_len < FILE_HEADER_LEN as u64 {
            return Err(Error::Storage(format!(
                "database file truncated: {file_len} byte(s)"
            )));
        }

        let mut header = vec![0_u8; FILE_HEADER_LEN];
        file.seek(SeekFrom::Start(0))
            .map_err(|source| Error::io(&path, source))?;
        file.read_exact(&mut header)
            .map_err(|source| Error::io(&path, source))?;

        if header[OFF_MAGIC..OFF_MAGIC + 4] != FILE_MAGIC {
            return Err(Error::Storage(format!(
                "invalid database magic in {}",
                path.display()
            )));
        }
        let version = read_u16(&header, OFF_VERSION)?;
        if version != FORMAT_VERSION {
            return Err(Error::Storage(format!(
                "unsupported format version {version} (expected {FORMAT_VERSION})"
            )));
        }
        let page_size = usize::try_from(read_u32(&header, OFF_PAGE_SIZE)?)
            .map_err(|_| Error::Storage("page_size does not fit in usize".to_owned()))?;
        validate_page_size(page_size)?;
        let page_count = read_u32(&header, OFF_PAGE_COUNT)?;
        let free_head = read_u32(&header, OFF_FREE_HEAD)?;
        let catalog_root = read_u32(&header, OFF_CATALOG_ROOT)?;
        let stored = read_u32(&header, OFF_CHECKSUM)?;
        let mut check = header.clone();
        write_u32(&mut check, OFF_CHECKSUM, 0)?;
        let computed = crc32(&check[..OFF_CHECKSUM]);
        if stored != computed {
            return Err(Error::Storage(format!(
                "meta header checksum mismatch: stored={stored:#010x} computed={computed:#010x}"
            )));
        }

        let expected_len = u64::from(page_count).saturating_mul(page_size as u64);
        if file_len < expected_len {
            return Err(Error::Storage(format!(
                "database file truncated: have {file_len} bytes, expected at least {expected_len}"
            )));
        }
        if page_count == 0 {
            return Err(Error::Storage(
                "database page_count must be at least 1".to_owned(),
            ));
        }
        if free_head >= page_count && free_head != 0 {
            return Err(Error::Storage(format!(
                "free list head {free_head} is out of range for page_count {page_count}"
            )));
        }
        if catalog_root >= page_count && catalog_root != 0 {
            return Err(Error::Storage(format!(
                "catalog root {catalog_root} is out of range for page_count {page_count}"
            )));
        }

        let mut checkpoint_lsn = 0_u64;
        if file_len >= (OFF_CHECKPOINT_LSN + 8) as u64 {
            let mut lsn_buf = [0_u8; 8];
            file.seek(SeekFrom::Start(OFF_CHECKPOINT_LSN as u64))
                .map_err(|source| Error::io(&path, source))?;
            if file.read_exact(&mut lsn_buf).is_ok() {
                checkpoint_lsn = u64::from_le_bytes(lsn_buf);
            }
        }

        Ok(Self {
            path,
            file,
            page_size,
            page_count,
            free_head,
            catalog_root,
            checkpoint_lsn,
        })
    }

    /// Creates with the default page size.
    ///
    /// # Errors
    ///
    /// Propagates [`FileManager::create`] errors.
    pub fn create_default(path: impl AsRef<Path>) -> Result<Self> {
        Self::create(path, default_page_size())
    }

    /// Returns the file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the page size.
    #[must_use]
    pub fn page_size(&self) -> usize {
        self.page_size
    }

    /// Returns the number of pages (including the meta page).
    #[must_use]
    pub fn page_count(&self) -> u32 {
        self.page_count
    }

    /// Returns the catalog root page id, or `None` when unset.
    #[must_use]
    pub fn catalog_root(&self) -> Option<PageId> {
        if self.catalog_root == 0 {
            None
        } else {
            Some(PageId(self.catalog_root))
        }
    }

    /// Sets the catalog root page id and writes the meta page.
    ///
    /// # Errors
    ///
    /// Returns storage errors when the page id is invalid or meta write fails.
    pub fn set_catalog_root(&mut self, page_id: Option<PageId>) -> Result<()> {
        let raw = page_id.map_or(0, page_id_raw);
        if raw >= self.page_count && raw != 0 {
            return Err(Error::Storage(format!(
                "catalog root {raw} is out of range for page_count {}",
                self.page_count
            )));
        }
        self.catalog_root = raw;
        self.write_meta()
    }

    /// Returns the durable checkpoint LSN stored in the meta page tail.
    #[must_use]
    pub fn checkpoint_lsn(&self) -> Lsn {
        Lsn(self.checkpoint_lsn)
    }

    /// Updates the checkpoint LSN and writes the meta page.
    ///
    /// # Errors
    ///
    /// Propagates meta write errors.
    pub fn set_checkpoint_lsn(&mut self, lsn: Lsn) -> Result<()> {
        self.checkpoint_lsn = lsn.0;
        self.write_meta()
    }

    /// Installs a full page image (used by WAL redo).
    ///
    /// Extends `page_count` when the image refers to a newly allocated page id.
    ///
    /// # Errors
    ///
    /// Returns storage errors for size mismatches or I/O failures.
    pub fn install_page_image(&mut self, page_id: PageId, bytes: &[u8]) -> Result<()> {
        if page_id == META_PAGE_ID {
            return Err(Error::Storage(
                "cannot install WAL image onto meta page 0".to_owned(),
            ));
        }
        if bytes.len() != self.page_size {
            return Err(Error::Storage(format!(
                "page image size {} does not match page_size {}",
                bytes.len(),
                self.page_size
            )));
        }
        let raw = page_id_raw(page_id);
        if raw >= self.page_count {
            self.page_count = raw.saturating_add(1);
            self.write_meta()?;
        }
        self.write_page_raw(page_id, bytes)
    }

    /// Allocates a heap page and returns its id.
    ///
    /// # Errors
    ///
    /// Returns I/O or storage errors.
    pub fn allocate_heap_page(&mut self) -> Result<PageId> {
        self.allocate_slotted_page(crate::page::PageType::Heap)
    }

    /// Allocates an index leaf page and returns its id.
    ///
    /// # Errors
    ///
    /// Returns I/O or storage errors.
    pub fn allocate_index_leaf_page(&mut self) -> Result<PageId> {
        self.allocate_slotted_page(crate::page::PageType::IndexLeaf)
    }

    /// Allocates an index internal page and returns its id.
    ///
    /// # Errors
    ///
    /// Returns I/O or storage errors.
    pub fn allocate_index_internal_page(&mut self) -> Result<PageId> {
        self.allocate_slotted_page(crate::page::PageType::IndexInternal)
    }

    fn allocate_slotted_page(&mut self, page_type: crate::page::PageType) -> Result<PageId> {
        let page_id = if self.free_head != 0 {
            let id = PageId(self.free_head);
            let mut raw = self.read_page_raw(id)?;
            let next = read_u32(&raw, 0)?;
            self.free_head = next;
            let page = match page_type {
                crate::page::PageType::Heap => SlottedPage::new_heap(id, self.page_size)?,
                crate::page::PageType::IndexLeaf => {
                    SlottedPage::new_index_leaf(id, self.page_size)?
                }
                crate::page::PageType::IndexInternal => {
                    SlottedPage::new_index_internal(id, self.page_size)?
                }
                other => {
                    return Err(Error::Storage(format!(
                        "cannot allocate slotted page of type {other:?}"
                    )));
                }
            };
            raw = page.into_bytes()?;
            self.write_page_raw(id, &raw)?;
            self.write_meta()?;
            id
        } else {
            let id = PageId(self.page_count);
            self.page_count = self
                .page_count
                .checked_add(1)
                .ok_or_else(|| Error::Storage("page_count overflow".to_owned()))?;
            let page = match page_type {
                crate::page::PageType::Heap => SlottedPage::new_heap(id, self.page_size)?,
                crate::page::PageType::IndexLeaf => {
                    SlottedPage::new_index_leaf(id, self.page_size)?
                }
                crate::page::PageType::IndexInternal => {
                    SlottedPage::new_index_internal(id, self.page_size)?
                }
                other => {
                    return Err(Error::Storage(format!(
                        "cannot allocate slotted page of type {other:?}"
                    )));
                }
            };
            self.write_page_raw(id, &page.into_bytes()?)?;
            self.write_meta()?;
            id
        };
        Ok(page_id)
    }

    /// Returns a page to the free list.
    ///
    /// # Errors
    ///
    /// Rejects freeing the meta page or unknown ids.
    pub fn free_page(&mut self, page_id: PageId) -> Result<()> {
        if page_id == META_PAGE_ID {
            return Err(Error::Storage("cannot free meta page 0".to_owned()));
        }
        if page_id_raw(page_id) >= self.page_count {
            return Err(Error::Storage(format!(
                "cannot free unknown page {}",
                page_id.0
            )));
        }
        let mut raw = vec![0_u8; self.page_size];
        write_u32(&mut raw, 0, self.free_head)?;
        self.write_page_raw(page_id, &raw)?;
        self.free_head = page_id_raw(page_id);
        self.write_meta()?;
        Ok(())
    }

    /// Reads and validates a slotted heap or index page.
    ///
    /// # Errors
    ///
    /// Returns I/O or page validation errors.
    pub fn read_heap_page(&mut self, page_id: PageId) -> Result<SlottedPage> {
        if page_id == META_PAGE_ID {
            return Err(Error::Storage(
                "page 0 is the meta page, not a heap page".to_owned(),
            ));
        }
        let raw = self.read_page_raw(page_id)?;
        SlottedPage::from_bytes(&raw)
    }

    /// Writes a slotted heap or index page to disk.
    ///
    /// # Errors
    ///
    /// Returns I/O or validation errors.
    pub fn write_heap_page(&mut self, page: &SlottedPage) -> Result<()> {
        let page_id = page.page_id()?;
        if page_id == META_PAGE_ID {
            return Err(Error::Storage(
                "cannot write slotted data to meta page".to_owned(),
            ));
        }
        if page_id_raw(page_id) >= self.page_count {
            return Err(Error::Storage(format!(
                "page {} is out of range",
                page_id.0
            )));
        }
        page.validate()?;
        let owned = page.clone();
        let bytes = owned.into_bytes()?;
        self.write_page_raw(page_id, &bytes)
    }

    /// Flushes file data to stable storage.
    ///
    /// # Errors
    ///
    /// Returns I/O errors from `sync_all`.
    pub fn sync(&mut self) -> Result<()> {
        self.file
            .sync_all()
            .map_err(|source| Error::io(&self.path, source))
    }

    fn write_meta(&mut self) -> Result<()> {
        let mut meta = vec![0_u8; self.page_size];
        meta[OFF_MAGIC..OFF_MAGIC + 4].copy_from_slice(&FILE_MAGIC);
        write_u16(&mut meta, OFF_VERSION, FORMAT_VERSION)?;
        write_u32(
            &mut meta,
            OFF_PAGE_SIZE,
            u32::try_from(self.page_size).map_err(|_| {
                Error::Storage(format!("page_size {} exceeds u32::MAX", self.page_size))
            })?,
        )?;
        write_u32(&mut meta, OFF_PAGE_COUNT, self.page_count)?;
        write_u32(&mut meta, OFF_FREE_HEAD, self.free_head)?;
        write_u32(&mut meta, OFF_CATALOG_ROOT, self.catalog_root)?;
        write_u32(&mut meta, OFF_CHECKSUM, 0)?;
        let sum = crc32(&meta[..OFF_CHECKSUM]);
        write_u32(&mut meta, OFF_CHECKSUM, sum)?;
        if meta.len() >= OFF_CHECKPOINT_LSN + 8 {
            meta[OFF_CHECKPOINT_LSN..OFF_CHECKPOINT_LSN + 8]
                .copy_from_slice(&self.checkpoint_lsn.to_le_bytes());
        }
        self.write_page_raw(META_PAGE_ID, &meta)
    }

    fn page_offset(&self, page_id: PageId) -> Result<u64> {
        let idx = u64::from(page_id_raw(page_id));
        idx.checked_mul(
            u64::try_from(self.page_size)
                .map_err(|_| Error::Storage("page_size does not fit in u64".to_owned()))?,
        )
        .ok_or_else(|| Error::Storage("page offset overflow".to_owned()))
    }

    fn read_page_raw(&mut self, page_id: PageId) -> Result<Vec<u8>> {
        if page_id_raw(page_id) >= self.page_count {
            return Err(Error::Storage(format!(
                "page {} is out of range (count {})",
                page_id.0, self.page_count
            )));
        }
        let offset = self.page_offset(page_id)?;
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|source| Error::io(&self.path, source))?;
        let mut buf = vec![0_u8; self.page_size];
        match self.file.read_exact(&mut buf) {
            Ok(()) => Ok(buf),
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => Err(Error::Storage(
                format!("truncated read of page {}", page_id.0),
            )),
            Err(err) => Err(Error::io(&self.path, err)),
        }
    }

    fn write_page_raw(&mut self, page_id: PageId, bytes: &[u8]) -> Result<()> {
        if bytes.len() != self.page_size {
            return Err(Error::Storage(format!(
                "page write size {} does not match page_size {}",
                bytes.len(),
                self.page_size
            )));
        }
        let offset = self.page_offset(page_id)?;
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|source| Error::io(&self.path, source))?;
        self.file
            .write_all(bytes)
            .map_err(|source| Error::io(&self.path, source))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn create_allocate_reopen() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.cdb");
        let mut fm = FileManager::create(&path, 256).unwrap();
        let page_id = fm.allocate_heap_page().unwrap();
        assert_eq!(page_id, PageId(1));

        let mut page = fm.read_heap_page(page_id).unwrap();
        let slot = page.insert(b"hello").unwrap();
        fm.write_heap_page(&page).unwrap();
        fm.sync().unwrap();
        drop(fm);

        let mut fm = FileManager::open(&path).unwrap();
        assert_eq!(fm.page_count(), 2);
        let page = fm.read_heap_page(page_id).unwrap();
        assert_eq!(page.get(slot).unwrap(), b"hello");
    }

    #[test]
    fn free_list_reuses_pages() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("free.cdb");
        let mut fm = FileManager::create_default(&path).unwrap();
        let a = fm.allocate_heap_page().unwrap();
        let b = fm.allocate_heap_page().unwrap();
        fm.free_page(a).unwrap();
        let c = fm.allocate_heap_page().unwrap();
        assert_eq!(c, a);
        let _ = b;
    }

    #[test]
    fn rejects_bad_magic() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bad.cdb");
        let mut fm = FileManager::create(&path, 256).unwrap();
        fm.sync().unwrap();
        drop(fm);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[0] = b'X';
        std::fs::write(&path, bytes).unwrap();
        let err = FileManager::open(&path).unwrap_err();
        assert!(err.to_string().contains("magic"));
    }

    #[test]
    fn rejects_truncated_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("trunc.cdb");
        FileManager::create(&path, 256).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..40]).unwrap();
        let err = FileManager::open(&path).unwrap_err();
        assert!(err.to_string().contains("truncated"));
    }
}
