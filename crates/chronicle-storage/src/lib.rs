//! Page-based storage and file management for ChronicleDB.
//!
//! Phase 4 provides slotted pages and a file manager. The SQL engine still uses
//! the in-memory catalog; Phase 5 will persist heap tables through this layer.

#![forbid(unsafe_code)]

pub mod checksum;
pub mod file_manager;
pub mod page;
pub mod row_codec;
pub mod slotted;

pub use file_manager::FileManager;
pub use page::{
    default_page_size, validate_page_size, PageType, FILE_HEADER_LEN, FILE_MAGIC, FORMAT_VERSION,
    PAGE_HEADER_LEN, SLOT_ENTRY_LEN,
};
pub use row_codec::{decode_row, encode_row, ROW_CODEC_VERSION};
pub use slotted::SlottedPage;
