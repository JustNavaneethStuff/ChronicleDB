# Roadmap

Development proceeds in independently reviewable phases. The workspace must remain compilable and testable after every phase.

## Phase 1 — Workspace and core types

- [x] Cargo workspace and crate boundaries
- [x] Shared identifiers and `Value`
- [x] Typed top-level errors
- [x] Public `Database` skeleton
- [x] CLI with `--help`
- [x] Formatting, Clippy, CI
- [x] README and architecture foundation

## Phase 2 — SQL lexer and parser

- [x] Tokenizer with source spans
- [x] Hand-written recursive-descent / Pratt parser
- [x] AST for `CREATE TABLE`, `INSERT`, basic `SELECT`
- [x] Parser error quality and tests
- [x] Wire parse validation through `Database::execute` / `query`

## Phase 3 — In-memory execution prototype

- [x] In-memory catalog and tables
- [x] Create / insert / select with filter and projection
- [x] ORDER BY / LIMIT / OFFSET, constraint checks
- [x] Interactive CLI REPL (`.help`, `.tables`, `.schema`, `.quit`)
- [x] End-to-end SQL before disk complexity

## Phase 4 — Page and file storage

- [x] File format, slotted pages, file manager
- [x] Persist and reopen pages; corruption tests
- [x] Storage format documentation matching the implementation

## Phase 5 — Persistent catalog and heap tables

- [x] Row encoding / decoding
- [x] Persistent catalog + heap page lists
- [x] Reopen and query persisted data
- [x] SQL `UPDATE` / `DELETE`

## Phase 6 — Buffer pool

- [x] Pin/unpin, dirty tracking, LRU, metrics
- [x] Heap and catalog I/O through the pool

## Phase 7 — B+ tree indexes

- [x] Persistent unique indexes, splits, range scans
- [x] Auto PK index + `CREATE [UNIQUE] INDEX`
- [x] Index maintenance on INSERT/UPDATE/DELETE

## Phase 8 — Query planning and optimization

- [x] Logical/physical plans, iterator execution, `EXPLAIN`
- [x] IndexLookup / IndexRange access paths for simple predicates

## Phase 9 — Transactions and locking

- [x] Begin/commit/rollback, table-level locks

## Phase 10 — WAL and recovery

- [x] Log-before-data, commit flush, crash simulations

## Phase 11 — Advanced queries

- [x] Aggregates (`COUNT` / `SUM` / `MIN` / `MAX`), `GROUP BY`
- [x] Single `INNER JOIN ... ON` with table aliases
- [x] Nested-loop join + hash aggregate physical operators

## Phase 12 — Hardening (current)

- [x] Proptest property tests (values, parse, pages, index keys)
- [x] Criterion microbenchmarks
- [x] Docs audit + MIT `LICENSE` + packaging metadata (`publish = false`)

## Fuzz-readiness

`tokenize` / `parse` accept `&str` and return structured errors without panicking, which keeps the door open for later `cargo-fuzz` integration (not started).
