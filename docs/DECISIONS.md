# Architecture Decision Records

## ADR-0001: Layered Cargo workspace

- **Status:** Accepted (Phase 1)
- **Context:** The engine spans SQL, storage, indexes, planning, and transactions.
- **Decision:** Split into focused crates with an acyclic dependency graph. Public users consume `chronicle-db`.
- **Consequences:** Slightly more boilerplate early; clearer boundaries and reviewable phases later.

## ADR-0002: No unsafe Rust initially

- **Status:** Accepted (Phase 1)
- **Context:** Portfolio and educational goals prioritize memory safety and reviewability.
- **Decision:** Forbid `unsafe` via crate attributes and workspace lints. Revisit only with documented justification.
- **Consequences:** Some performance techniques are deferred; correctness comes first.

## ADR-0003: Default page size 4096

- **Status:** Accepted (Phase 1)
- **Context:** Common OS page size and a practical unit for buffer-pool teaching.
- **Decision:** `DEFAULT_PAGE_SIZE = 4096`, configurable at open time for experiments.
- **Consequences:** On-disk format must record page size; mismatched opens will be rejected once persistence lands.

## ADR-0004: NULL inequality and bit-exact floats

- **Status:** Accepted (Phase 1)
- **Context:** Need deterministic `Value` equality before expression evaluation exists.
- **Decision:** `NULL` never equals any value (including `NULL`). Floats compare via `to_bits()`.
- **Consequences:** Matches three-valued SQL intuition for NULL equality; float `-0.0` ≠ `0.0` until SQL numeric rules are introduced deliberately.

## ADR-0005: Hand-written lexer and Pratt parser

- **Status:** Accepted (Phase 2)
- **Context:** Portfolio clarity matters more than generator convenience; expression precedence is non-trivial.
- **Decision:** Implement a hand-written lexer and recursive-descent statement parser with a Pratt parser for expressions. Keep parsing free of catalog lookups.
- **Consequences:** More code to maintain, but architecture and error spans stay explicit. Semantic analysis can evolve independently in Phase 3+.

## ADR-0006: In-memory execution before persistence

- **Status:** Accepted (Phase 3)
- **Context:** Disk formats, buffer pools, and recovery add complexity that obscures SQL/catalog bugs.
- **Decision:** Execute `CREATE TABLE` / `INSERT` / `SELECT` against a process-local catalog and heap table first. Keep the database path in the public API for later persistence.
- **Consequences:** End-to-end SQL works early; data is ephemeral until Phase 4–5.

## ADR-0007: Hand-designed slotted pages and CRC-32

- **Status:** Accepted (Phase 4)
- **Context:** Portfolio clarity and deterministic on-disk layouts matter more than serializer convenience.
- **Decision:** Use fixed little-endian page/file headers, slotted heap pages, stable `RecordId`s with tombstone slots, and CRC-32 checks. Document every offset in `docs/STORAGE_FORMAT.md`.
- **Consequences:** More encoding code to maintain; corruption is detectable; SQL still uses in-memory tables until Phase 5 wires heap persistence.

## ADR-0008: Catalog blob + heap page lists

- **Status:** Accepted (Phase 5)
- **Context:** Need durable schemas and rows without a full system-catalog heap manager yet.
- **Decision:** Store catalog metadata as one record on a dedicated heap page referenced from the meta header; each user table tracks an ordered list of heap page ids. Encode rows with an explicit tag/length codec.
- **Consequences:** Simple reopen path; catalog size is limited to one page for now; page chains grow per table as inserts fill pages.

## ADR-0009: Fixed-capacity LRU buffer pool

- **Status:** Accepted (Phase 6)
- **Context:** Every heap read/write was hitting the file manager; teaching pin/unpin and replacement needs an explicit frame table.
- **Decision:** Put a fixed-capacity buffer pool in front of `FileManager` with pin/unpin, dirty bits, LRU eviction of unpinned frames, and hit/miss/eviction/flush metrics. Catalog and heap ops pin pages; `sync` flushes dirty frames then `fsync`s.
- **Consequences:** Repeated scans hit cached pages; tiny pools can exhaust when every frame is pinned; meta page still bypasses the pool.

## ADR-0010: Slotted B+ tree index pages

- **Status:** Accepted (Phase 7)
- **Context:** Need persistent unique indexes with splits and range scans without inventing a second page allocator.
- **Decision:** Store B+ tree nodes as slotted pages (`IndexLeaf` / `IndexInternal`), rebuild sorted entries on mutation, auto-create a unique index for `PRIMARY KEY`, and support `CREATE [UNIQUE] INDEX`. Catalog version 2 persists index metadata and roots.
- **Consequences:** Simple page reuse via the buffer pool; rebuild-on-write is clear for teaching but not the densest packing; no leaf merges yet on delete.

## ADR-0011: Logical/physical plans with volcano iterators

- **Status:** Accepted (Phase 8)
- **Context:** Direct heap-scan SELECT hid access-path choices and made EXPLAIN impossible.
- **Decision:** Build a logical tree (`Scan`/`Filter`/`Sort`/`Limit`/`Project`), optimize to physical operators including `IndexLookup`/`IndexRange` for simple indexed predicates, execute via volcano-style `next_tuple` iterators, and expose trees through `EXPLAIN SELECT`.
- **Consequences:** Clear teaching pipeline; residual filters keep results correct when bounds are inclusive-only; no cost-based optimization yet.

## ADR-0012: Table locks before WAL

- **Status:** Accepted (Phase 9)
- **Context:** Need `BEGIN`/`COMMIT`/`ROLLBACK` and concurrency teaching without crash recovery yet.
- **Decision:** One open transaction per `Database`, table-level Shared/Exclusive locks, catalog snapshot + buffer-pool dirty retention for rollback, sync only on commit/autocommit success. Defer WAL to Phase 10.
- **Consequences:** Correct rollback for process-local failures; no crash safety; dirty pages stay pinned in the pool until commit.

## ADR-0013: Commit-time full-page WAL

- **Status:** Accepted (Phase 10)
- **Context:** Need crash recovery without inventing undo logging or page LSNs yet; Phase 9 already keeps dirty pages resident until commit.
- **Decision:** Append-only `{db}.wal` with CRC-framed `PageImage` + `Commit` records; log dirty pages then `fsync` WAL before data flush; redo committed images on open; store checkpoint LSN in meta page tail (offset 32); truncate WAL after checkpoint. Keep snapshot rollback for live `ROLLBACK`.
- **Consequences:** Simple teaching model and crash tests; WAL can be large for wide dirty sets; no undo/CLR or fuzzy checkpoints.

## ADR-0014: Nested-loop join and hash aggregate

- **Status:** Accepted (Phase 11)
- **Context:** Need teaching-friendly multi-table queries and aggregates without a cost model or advanced join methods.
- **Decision:** Support at most one `INNER JOIN ... ON` via nested loops; implement `COUNT`/`SUM`/`MIN`/`MAX` and `GROUP BY` with an in-memory hash aggregate; keep index pushdown for single-table filters only; defer `HAVING`, `AVG`, and outer/multi-joins.
- **Consequences:** Clear operator pipeline in `EXPLAIN`; join/aggregate work is materializing and memory-bound; no join reordering.

## ADR-0015: Property tests and workspace-only packaging

- **Status:** Accepted (Phase 12)
- **Context:** Hardening should catch invariants without claiming production packaging or crates.io distribution.
- **Decision:** Add focused Proptest suites and Criterion microbenchmarks; ship an MIT `LICENSE`; set the real GitHub `repository` URL; mark all crates `publish = false` for workspace/`cargo install --path` use.
- **Consequences:** Stronger regression signal on core codecs and the SQL frontend; no publish pipeline to maintain; benches are educational only.
