# Storage format

ChronicleDB uses an explicit little-endian binary layout. Core structures are
serialized by hand (not via a general-purpose object serializer).

**Format version:** `1`  
**Endianness:** little-endian  
**Default page size:** `4096` bytes (power of two, must fit in `u16` offsets)  
**Compatibility:** files with a different magic or version are rejected on open.

## File layout

```text
offset 0                  page_size
|-------------------------|-------------------------|----
| page 0 (meta)           | page 1 (heap/free/...)  | ...
|-------------------------|-------------------------|----
```

Page `N` begins at file offset `N * page_size`.

## Meta page / file header (page 0)

The first [`FILE_HEADER_LEN`](../crates/chronicle-storage/src/page.rs) = **32** bytes:

| Offset | Size | Field | Description |
| --- | --- | --- | --- |
| 0 | 4 | `magic` | ASCII `CNDB` (`0x434E4442` LE bytes) |
| 4 | 2 | `version` | Format version (`1`) |
| 6 | 2 | `reserved` | Must be zero |
| 8 | 4 | `page_size` | Page size in bytes |
| 12 | 4 | `page_count` | Total pages including meta (≥ 1) |
| 16 | 4 | `free_list_head` | Head page id of free list, or `0` |
| 20 | 4 | `catalog_root` | Heap page id holding the catalog record, or `0` |
| 24 | 4 | `reserved` | Must be zero |
| 28 | 4 | `checksum` | CRC-32 of bytes `0..28` with this field treated as zero |

Remaining bytes of page 0 are zero-filled.

### Free list

Freed data pages are linked as a singly linked list. A free page stores the next
free page id as a little-endian `u32` at offset `0`. `free_list_head == 0` means
the list is empty. Page 0 is never freed.

## Heap (slotted) page layout

| Offset | Size | Field | Description |
| --- | --- | --- | --- |
| 0 | 4 | `page_id` | Page number |
| 4 | 1 | `page_type` | `2` = heap |
| 5 | 1 | `flags` | Reserved (0) |
| 6 | 2 | `slot_count` | Directory entries (includes deleted slots) |
| 8 | 2 | `lower` | End of slot directory / start of free space |
| 10 | 2 | `upper` | Start of record region |
| 12 | 4 | `checksum` | CRC-32 of the page with this field zeroed |

Constants:

- `PAGE_HEADER_LEN = 16`
- `SLOT_ENTRY_LEN = 4`

```text
0          16      lower              upper           page_size
|----------|-------|-------------------|---------------|
| header   | slots | free space        | records       |
|----------|-------|-------------------|---------------|
```

### Slot directory entry

Slots begin at offset 16. Entry `i` is at `16 + 4*i`:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 2 | record `offset` |
| 2 | 2 | record `length` (`0` = deleted) |

Records grow downward from the end of the page. Free space is `upper - lower`.

### Record identifiers

`RecordId { page_id, slot_id }` is stable:

- Deleting a record sets `length = 0` but keeps the slot index.
- Later inserts may reuse deleted slots.
- Compaction rewrites live records tightly and **preserves slot indices**.
- Moved/updated records that relocate within a page keep the same `slot_id`.

### Heap tuple codec (Phase 5)

Each live slotted record stores one encoded row:

| Field | Size | Notes |
| --- | --- | --- |
| `codec_version` | 2 | Currently `1` |
| `column_count` | 2 | |
| values… | variable | tag + payload |

Value tags: `0=NULL`, `1=INTEGER(i64)`, `2=FLOAT(f64 bits)`, `3=BOOLEAN(u8)`, `4=TEXT(u32 len + bytes)`.

### Catalog record (Phase 5)

The catalog root page stores a single record (slot 0) with magic `CATS`, version `1`,
id counters, and per-table schema plus heap page id lists. See `chronicle-catalog::persist`.

### Checksums

CRC-32 (ISO-HDLC / zlib polynomial, reflected, init/xor `0xFFFFFFFF`) protects
meta headers and heap pages. Corrupt bytes should fail validation on read.

### Page types

| Value | Name | Phase |
| --- | --- | --- |
| 1 | Meta | 4 |
| 2 | Heap | 4 |
| 3 | Free (logical; free pages are identified via the free list) | 4 |
| 4 | Index leaf (slotted B+ tree leaf) | 7 |
| 5 | Index internal (slotted B+ tree internal) | 7 |

Index leaf/internal pages reuse the slotted layout. Slot 0 holds node metadata
(`next_leaf` or `rightmost` child). Remaining slots store sorted key entries
(leaf: key + `RecordId`; internal: separator key + child `PageId`).

### Checkpoint LSN (Phase 10)

Meta page bytes `32..40` store a little-endian `u64` checkpoint LSN (outside the
checksummed 32-byte header). Value `0` means no checkpoint.

## WAL file (`{db}.wal`)

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | magic `CWAL` |
| 4 | 2 | version (`1`) |
| 6 | 2 | reserved (`0`) |

Records append after the header:

| Field | Size | Notes |
| --- | --- | --- |
| `payload_len` | 4 | little-endian |
| `crc32` | 4 | CRC of payload |
| `payload` | variable | kind + body |

Payload kinds: `1 = PageImage` (`lsn u64`, `txn_id u64`, `page_id u32`, `len u32`, bytes),
`2 = Commit` (`lsn u64`, `txn_id u64`).

## Phase status

Phases 4–10 cover pages, heaps, buffer pool, indexes, and WAL redo. See [ROADMAP.md](ROADMAP.md).
