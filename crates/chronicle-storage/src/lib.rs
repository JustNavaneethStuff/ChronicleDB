//! Page-based storage, file management, and buffer pool for ChronicleDB.
//!
//! Phase 6 adds a fixed-capacity buffer pool in front of the file manager so
//! heap access goes through pin/unpin with LRU eviction and dirty tracking.

#![forbid(unsafe_code)]

pub mod buffer_pool;
pub mod checksum;
pub mod file_manager;
pub mod page;
pub mod row_codec;
pub mod slotted;

pub use buffer_pool::{BufferPool, BufferPoolMetrics, FrameId, DEFAULT_BUFFER_POOL_CAPACITY};
pub use checksum::crc32;
pub use file_manager::FileManager;
pub use page::{
    default_page_size, validate_page_size, PageType, FILE_HEADER_LEN, FILE_MAGIC, FORMAT_VERSION,
    PAGE_HEADER_LEN, SLOT_ENTRY_LEN,
};
pub use row_codec::{decode_row, encode_row, ROW_CODEC_VERSION};
pub use slotted::SlottedPage;
