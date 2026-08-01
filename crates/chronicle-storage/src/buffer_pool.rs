//! Fixed-capacity buffer pool with pin/unpin, dirty tracking, and LRU eviction.
//!
//! # Model
//!
//! - Frames hold one slotted heap page each.
//! - [`BufferPool::pin`] loads a page on miss (or bumps the pin count on hit).
//! - Callers mutate through [`BufferPool::get_page_mut`], then
//!   [`BufferPool::mark_dirty`] + [`BufferPool::unpin`].
//! - Unpinned frames participate in LRU replacement. Dirty victims are flushed
//!   to the [`crate::FileManager`] before reuse.
//! - Meta-page catalog pointers still go through the file manager directly.

use std::collections::{HashMap, VecDeque};

use chronicle_common::{Error, Lsn, PageId, Result};

use crate::file_manager::FileManager;
use crate::slotted::SlottedPage;

/// Default number of frames when opening a database.
pub const DEFAULT_BUFFER_POOL_CAPACITY: usize = 64;

/// Index of a frame inside the pool.
pub type FrameId = usize;

/// Counters for buffer-pool teaching and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BufferPoolMetrics {
    /// Pin requests satisfied from an in-memory frame.
    pub hits: u64,
    /// Pin requests that required a disk read.
    pub misses: u64,
    /// Frames reused after eviction.
    pub evictions: u64,
    /// Dirty page writes to the file manager.
    pub flushes: u64,
    /// Successful pin operations.
    pub pins: u64,
    /// Successful unpin operations.
    pub unpins: u64,
}

#[derive(Debug)]
struct Frame {
    page_id: Option<PageId>,
    pin_count: u32,
    dirty: bool,
    page: Option<SlottedPage>,
}

impl Frame {
    fn empty() -> Self {
        Self {
            page_id: None,
            pin_count: 0,
            dirty: false,
            page: None,
        }
    }

    fn is_free(&self) -> bool {
        self.page_id.is_none()
    }
}

/// In-memory cache of heap pages backed by a [`FileManager`].
#[derive(Debug)]
pub struct BufferPool {
    file: FileManager,
    frames: Vec<Frame>,
    page_table: HashMap<PageId, FrameId>,
    /// Unpinned frames ordered LRU → MRU (`front` is the next eviction victim).
    lru: VecDeque<FrameId>,
    metrics: BufferPoolMetrics,
    /// When true, dirty frames are not flushed on eviction (txn rollback safety).
    txn_active: bool,
    /// Pages allocated while [`Self::txn_active`] is set (freed on abort).
    txn_allocated: Vec<PageId>,
}

impl BufferPool {
    /// Creates a pool wrapping `file` with `capacity` frames.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when `capacity` is zero.
    pub fn new(file: FileManager, capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(Error::Storage(
                "buffer pool capacity must be greater than zero".to_owned(),
            ));
        }
        let frames = (0..capacity).map(|_| Frame::empty()).collect();
        Ok(Self {
            file,
            frames,
            page_table: HashMap::new(),
            lru: VecDeque::new(),
            metrics: BufferPoolMetrics::default(),
            txn_active: false,
            txn_allocated: Vec::new(),
        })
    }

    /// Creates a pool with [`DEFAULT_BUFFER_POOL_CAPACITY`] frames.
    ///
    /// # Errors
    ///
    /// Propagates [`BufferPool::new`] errors.
    pub fn with_defaults(file: FileManager) -> Result<Self> {
        Self::new(file, DEFAULT_BUFFER_POOL_CAPACITY)
    }

    /// Returns a snapshot of pool metrics.
    #[must_use]
    pub fn metrics(&self) -> BufferPoolMetrics {
        self.metrics
    }

    /// Returns the configured frame capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.frames.len()
    }

    /// Returns the page size of the underlying file.
    #[must_use]
    pub fn page_size(&self) -> usize {
        self.file.page_size()
    }

    /// Returns the database file path.
    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        self.file.path()
    }

    /// Returns the catalog root page id.
    #[must_use]
    pub fn catalog_root(&self) -> Option<PageId> {
        self.file.catalog_root()
    }

    /// Sets the catalog root page id on the meta page.
    ///
    /// # Errors
    ///
    /// Propagates file-manager errors.
    pub fn set_catalog_root(&mut self, page_id: Option<PageId>) -> Result<()> {
        self.file.set_catalog_root(page_id)
    }

    /// Allocates a new heap page on disk (not yet pinned).
    ///
    /// # Errors
    ///
    /// Propagates file-manager allocation errors.
    pub fn allocate_heap_page(&mut self) -> Result<PageId> {
        let page_id = self.file.allocate_heap_page()?;
        self.record_allocation(page_id);
        Ok(page_id)
    }

    /// Allocates a new index leaf page on disk (not yet pinned).
    ///
    /// # Errors
    ///
    /// Propagates file-manager allocation errors.
    pub fn allocate_index_leaf_page(&mut self) -> Result<PageId> {
        let page_id = self.file.allocate_index_leaf_page()?;
        self.record_allocation(page_id);
        Ok(page_id)
    }

    /// Allocates a new index internal page on disk (not yet pinned).
    ///
    /// # Errors
    ///
    /// Propagates file-manager allocation errors.
    pub fn allocate_index_internal_page(&mut self) -> Result<PageId> {
        let page_id = self.file.allocate_index_internal_page()?;
        self.record_allocation(page_id);
        Ok(page_id)
    }

    /// Marks the start of a transactional unit of work.
    ///
    /// Dirty frames will not be flushed on eviction until
    /// [`Self::end_transaction_work`] or [`Self::abort_transaction_work`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when a transaction is already active on the pool.
    pub fn begin_transaction_work(&mut self) -> Result<()> {
        if self.txn_active {
            return Err(Error::Storage(
                "buffer pool already has an active transaction".to_owned(),
            ));
        }
        self.txn_active = true;
        self.txn_allocated.clear();
        Ok(())
    }

    /// Ends transactional protection after a successful commit (caller syncs).
    pub fn end_transaction_work(&mut self) {
        self.txn_active = false;
        self.txn_allocated.clear();
    }

    /// Rolls back in-memory dirty pages and frees pages allocated in this txn.
    ///
    /// Existing dirty pages are reloaded from disk. Newly allocated pages are
    /// discarded from the pool and returned to the free list.
    ///
    /// # Errors
    ///
    /// Propagates reload or free-list errors.
    pub fn abort_transaction_work(&mut self) -> Result<()> {
        if !self.txn_active {
            return Err(Error::Storage(
                "buffer pool has no active transaction to abort".to_owned(),
            ));
        }

        let allocated: Vec<PageId> = self.txn_allocated.drain(..).collect();
        let dirty_frames: Vec<FrameId> = self
            .frames
            .iter()
            .enumerate()
            .filter_map(|(id, frame)| {
                if frame.dirty && frame.page_id.is_some() {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();

        for frame_id in dirty_frames {
            let Some(page_id) = self.frames[frame_id].page_id else {
                continue;
            };
            if allocated.contains(&page_id) {
                self.discard_frame(frame_id);
                continue;
            }
            if self.frames[frame_id].pin_count != 0 {
                return Err(Error::Storage(format!(
                    "cannot abort: page {} is still pinned",
                    page_id.0
                )));
            }
            let page = self.file.read_heap_page(page_id)?;
            self.frames[frame_id].page = Some(page);
            self.frames[frame_id].dirty = false;
        }

        for page_id in allocated {
            if let Some(&frame_id) = self.page_table.get(&page_id) {
                if self.frames[frame_id].pin_count != 0 {
                    return Err(Error::Storage(format!(
                        "cannot abort: allocated page {} is still pinned",
                        page_id.0
                    )));
                }
                self.discard_frame(frame_id);
            }
            self.file.free_page(page_id)?;
        }

        self.txn_active = false;
        Ok(())
    }

    fn record_allocation(&mut self, page_id: PageId) {
        if self.txn_active {
            self.txn_allocated.push(page_id);
        }
    }

    fn discard_frame(&mut self, frame_id: FrameId) {
        if let Some(page_id) = self.frames[frame_id].page_id {
            self.page_table.remove(&page_id);
        }
        self.remove_from_lru(frame_id);
        self.frames[frame_id] = Frame::empty();
    }

    /// Pins `page_id`, loading it from disk on a miss.
    ///
    /// # Errors
    ///
    /// Returns storage errors when the page cannot be loaded or the pool is
    /// exhausted (every frame pinned).
    pub fn pin(&mut self, page_id: PageId) -> Result<FrameId> {
        if let Some(&frame_id) = self.page_table.get(&page_id) {
            self.metrics.hits = self.metrics.hits.saturating_add(1);
            self.metrics.pins = self.metrics.pins.saturating_add(1);
            let was_unpinned = self.frames[frame_id].pin_count == 0;
            if was_unpinned {
                self.remove_from_lru(frame_id);
            }
            self.frames[frame_id].pin_count = self.frames[frame_id].pin_count.saturating_add(1);
            return Ok(frame_id);
        }

        self.metrics.misses = self.metrics.misses.saturating_add(1);
        let frame_id = self.acquire_frame()?;
        let page = self.file.read_heap_page(page_id)?;
        self.frames[frame_id] = Frame {
            page_id: Some(page_id),
            pin_count: 1,
            dirty: false,
            page: Some(page),
        };
        self.page_table.insert(page_id, frame_id);
        self.metrics.pins = self.metrics.pins.saturating_add(1);
        Ok(frame_id)
    }

    /// Decrements the pin count for `frame_id`.
    ///
    /// When the count reaches zero the frame becomes eligible for LRU eviction.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] for unknown frames or over-unpin.
    pub fn unpin(&mut self, frame_id: FrameId) -> Result<()> {
        let frame = self
            .frames
            .get_mut(frame_id)
            .ok_or_else(|| Error::Storage(format!("unknown frame id {frame_id}")))?;
        if frame.is_free() {
            return Err(Error::Storage(format!("frame {frame_id} is empty")));
        }
        if frame.pin_count == 0 {
            return Err(Error::Storage(format!(
                "frame {frame_id} is already unpinned"
            )));
        }
        frame.pin_count -= 1;
        if frame.pin_count == 0 {
            self.lru.push_back(frame_id);
        }
        self.metrics.unpins = self.metrics.unpins.saturating_add(1);
        Ok(())
    }

    /// Marks a pinned frame dirty so it will be written on flush/eviction.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] for empty or unknown frames.
    pub fn mark_dirty(&mut self, frame_id: FrameId) -> Result<()> {
        let frame = self
            .frames
            .get_mut(frame_id)
            .ok_or_else(|| Error::Storage(format!("unknown frame id {frame_id}")))?;
        if frame.is_free() {
            return Err(Error::Storage(format!("frame {frame_id} is empty")));
        }
        frame.dirty = true;
        Ok(())
    }

    /// Returns an immutable reference to the page in `frame_id`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the frame is empty.
    pub fn get_page(&self, frame_id: FrameId) -> Result<&SlottedPage> {
        self.frames
            .get(frame_id)
            .and_then(|frame| frame.page.as_ref())
            .ok_or_else(|| Error::Storage(format!("frame {frame_id} has no page")))
    }

    /// Returns a mutable reference to the page in `frame_id`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the frame is empty.
    pub fn get_page_mut(&mut self, frame_id: FrameId) -> Result<&mut SlottedPage> {
        self.frames
            .get_mut(frame_id)
            .and_then(|frame| frame.page.as_mut())
            .ok_or_else(|| Error::Storage(format!("frame {frame_id} has no page")))
    }

    /// Writes every dirty frame to disk without requiring unpin.
    ///
    /// # Errors
    ///
    /// Propagates write errors from the file manager.
    pub fn flush_all(&mut self) -> Result<()> {
        for frame_id in 0..self.frames.len() {
            self.flush_frame(frame_id)?;
        }
        Ok(())
    }

    /// Flushes dirty frames and syncs the underlying file.
    ///
    /// # Errors
    ///
    /// Propagates flush or sync errors.
    pub fn sync(&mut self) -> Result<()> {
        self.flush_all()?;
        self.file.sync()
    }

    /// Returns full-page images for every dirty frame (WAL redo payload).
    ///
    /// # Errors
    ///
    /// Propagates page encoding errors.
    pub fn dirty_page_images(&self) -> Result<Vec<(PageId, Vec<u8>)>> {
        let mut out = Vec::new();
        for frame in &self.frames {
            if !frame.dirty {
                continue;
            }
            let page_id = frame
                .page_id
                .ok_or_else(|| Error::Storage("dirty frame is missing a page id".to_owned()))?;
            let page = frame
                .page
                .as_ref()
                .ok_or_else(|| Error::Storage(format!("dirty page {} has no body", page_id.0)))?;
            out.push((page_id, page.clone().into_bytes()?));
        }
        Ok(out)
    }

    /// Returns the durable checkpoint LSN from the meta page.
    #[must_use]
    pub fn checkpoint_lsn(&self) -> Lsn {
        self.file.checkpoint_lsn()
    }

    /// Persists a checkpoint LSN after WAL-backed data sync.
    ///
    /// # Errors
    ///
    /// Propagates meta write errors.
    pub fn set_checkpoint_lsn(&mut self, lsn: Lsn) -> Result<()> {
        self.file.set_checkpoint_lsn(lsn)
    }

    fn flush_frame(&mut self, frame_id: FrameId) -> Result<()> {
        let dirty = self.frames[frame_id].dirty;
        if !dirty {
            return Ok(());
        }
        let page = self.frames[frame_id]
            .page
            .as_ref()
            .ok_or_else(|| Error::Storage(format!("dirty frame {frame_id} has no page")))?
            .clone();
        self.file.write_heap_page(&page)?;
        self.frames[frame_id].dirty = false;
        self.metrics.flushes = self.metrics.flushes.saturating_add(1);
        Ok(())
    }

    fn acquire_frame(&mut self) -> Result<FrameId> {
        if let Some(frame_id) = self.frames.iter().position(Frame::is_free) {
            return Ok(frame_id);
        }
        let mut skipped_dirty = Vec::new();
        while let Some(frame_id) = self.lru.pop_front() {
            if self.frames[frame_id].pin_count != 0 || self.frames[frame_id].is_free() {
                continue;
            }
            if self.txn_active && self.frames[frame_id].dirty {
                // Keep dirty pages resident until commit/abort.
                skipped_dirty.push(frame_id);
                continue;
            }
            self.evict_frame(frame_id)?;
            for id in skipped_dirty {
                self.lru.push_back(id);
            }
            return Ok(frame_id);
        }
        for id in skipped_dirty {
            self.lru.push_back(id);
        }
        Err(Error::Storage(if self.txn_active {
            "buffer pool exhausted during transaction: cannot evict dirty frames".to_owned()
        } else {
            "buffer pool exhausted: all frames are pinned".to_owned()
        }))
    }

    fn evict_frame(&mut self, frame_id: FrameId) -> Result<()> {
        self.flush_frame(frame_id)?;
        if let Some(page_id) = self.frames[frame_id].page_id {
            self.page_table.remove(&page_id);
        }
        self.frames[frame_id] = Frame::empty();
        self.metrics.evictions = self.metrics.evictions.saturating_add(1);
        Ok(())
    }

    fn remove_from_lru(&mut self, frame_id: FrameId) {
        self.lru.retain(|&id| id != frame_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn open_pool(capacity: usize) -> (TempDir, BufferPool) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("pool.cdb");
        let file = FileManager::create(&path, 256).unwrap();
        let pool = BufferPool::new(file, capacity).unwrap();
        (dir, pool)
    }

    #[test]
    fn pin_hit_miss_and_metrics() {
        let (_dir, mut pool) = open_pool(4);
        let page_id = pool.allocate_heap_page().unwrap();

        let f1 = pool.pin(page_id).unwrap();
        assert_eq!(pool.metrics().misses, 1);
        assert_eq!(pool.metrics().hits, 0);
        pool.unpin(f1).unwrap();

        let f2 = pool.pin(page_id).unwrap();
        assert_eq!(f1, f2);
        assert_eq!(pool.metrics().hits, 1);
        assert_eq!(pool.metrics().misses, 1);
        pool.unpin(f2).unwrap();
    }

    #[test]
    fn dirty_data_survives_flush() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("dirty.cdb");
        let page_id;
        {
            let file = FileManager::create(&path, 256).unwrap();
            let mut pool = BufferPool::new(file, 2).unwrap();
            page_id = pool.allocate_heap_page().unwrap();
            let frame = pool.pin(page_id).unwrap();
            pool.get_page_mut(frame).unwrap().insert(b"hello").unwrap();
            pool.mark_dirty(frame).unwrap();
            pool.unpin(frame).unwrap();
            pool.sync().unwrap();
            assert!(pool.metrics().flushes >= 1);
        }

        let file = FileManager::open(&path).unwrap();
        let mut pool = BufferPool::new(file, 2).unwrap();
        let frame = pool.pin(page_id).unwrap();
        let bytes = pool
            .get_page(frame)
            .unwrap()
            .get(chronicle_common::SlotId(0))
            .unwrap();
        assert_eq!(bytes, b"hello");
        pool.unpin(frame).unwrap();
    }

    #[test]
    fn lru_evicts_unpinned_frames() {
        let (_dir, mut pool) = open_pool(2);
        let a = pool.allocate_heap_page().unwrap();
        let b = pool.allocate_heap_page().unwrap();
        let c = pool.allocate_heap_page().unwrap();

        let fa = pool.pin(a).unwrap();
        pool.unpin(fa).unwrap();
        let fb = pool.pin(b).unwrap();
        pool.unpin(fb).unwrap();

        // Capacity 2: pinning C must evict the LRU victim (A).
        let fc = pool.pin(c).unwrap();
        pool.unpin(fc).unwrap();
        assert_eq!(pool.metrics().evictions, 1);

        let before_misses = pool.metrics().misses;
        let fa2 = pool.pin(a).unwrap();
        assert_eq!(pool.metrics().misses, before_misses + 1);
        pool.unpin(fa2).unwrap();
    }

    #[test]
    fn refuses_zero_capacity() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zero.cdb");
        let file = FileManager::create(&path, 256).unwrap();
        let err = BufferPool::new(file, 0).unwrap_err();
        assert!(matches!(err, Error::Storage(_)));
    }

    #[test]
    fn exhausted_when_all_pinned() {
        let (_dir, mut pool) = open_pool(1);
        let a = pool.allocate_heap_page().unwrap();
        let b = pool.allocate_heap_page().unwrap();
        let _fa = pool.pin(a).unwrap();
        let err = pool.pin(b).unwrap_err();
        assert!(err.to_string().contains("exhausted"));
    }

    #[test]
    fn abort_transaction_reloads_dirty_pages() {
        let (_dir, mut pool) = open_pool(4);
        let page_id = pool.allocate_heap_page().unwrap();
        {
            let frame = pool.pin(page_id).unwrap();
            pool.get_page_mut(frame)
                .unwrap()
                .insert(b"committed")
                .unwrap();
            pool.mark_dirty(frame).unwrap();
            pool.unpin(frame).unwrap();
            pool.sync().unwrap();
        }

        pool.begin_transaction_work().unwrap();
        {
            let frame = pool.pin(page_id).unwrap();
            pool.get_page_mut(frame).unwrap().insert(b"dirty").unwrap();
            pool.mark_dirty(frame).unwrap();
            pool.unpin(frame).unwrap();
        }
        pool.abort_transaction_work().unwrap();

        let frame = pool.pin(page_id).unwrap();
        let bytes = pool
            .get_page(frame)
            .unwrap()
            .get(chronicle_common::SlotId(0))
            .unwrap();
        assert_eq!(bytes, b"committed");
        pool.unpin(frame).unwrap();
    }
}
