# Architecture

ChronicleDB is a Cargo workspace of layered crates. Dependencies point downward only; there are no cycles.

## Design goals

- Memory-safe systems code in stable Rust (no `unsafe` in the initial implementation).
- Explicit on-disk formats designed and documented by hand.
- Clear separation: SQL frontend → catalog/semantics → planning → execution → storage.
- Portfolio-quality tests and docs at every phase.
- Honest feature boundaries: no ACID or crash-safety claims before mechanisms exist.

## Crate responsibilities

| Crate | Responsibility |
| --- | --- |
| `chronicle-common` | IDs, `Value`, `DataType`, top-level `Error` |
| `chronicle-sql` | Lexer, parser, AST, semantic validation |
| `chronicle-storage` | Pages, file manager, buffer pool |
| `chronicle-catalog` | Tables, columns, indexes, schema version |
| `chronicle-index` | Disk-backed B+ trees |
| `chronicle-query` | Logical/physical plans, optimizer, iterators |
| `chronicle-transaction` | Txns, locks, WAL, recovery |
| `chronicle-db` | Small public API façade |
| `chronicle-cli` | Interactive shell and utilities |
| `chronicle-test-support` | Temp dirs and shared fixtures |

## Dependency graph

```mermaid
flowchart BT
  common[chronicle-common]
  testSupport[chronicle-test-support]
  sql[chronicle-sql]
  storage[chronicle-storage]
  catalog[chronicle-catalog]
  index[chronicle-index]
  query[chronicle-query]
  txn[chronicle-transaction]
  db[chronicle-db]
  cli[chronicle-cli]

  testSupport --> common
  sql --> common
  storage --> common
  catalog --> common
  index --> common
  query --> common
  txn --> common
  db --> common
  db --> sql
  db --> storage
  db --> catalog
  db --> index
  db --> query
  db --> txn
  cli --> db
```

Phase 1 keeps intermediate crates as skeletons depending only on `chronicle-common`. Later phases add edges such as `catalog → storage`, `index → storage`, and `query → sql/catalog/index/storage` without introducing cycles.

## Public API boundary

External users depend on `chronicle-db` (and optionally the `chronicle` binary). Internal crates are implementation details even if they are path dependencies within the workspace.

## SQL frontend (Phase 2)

`chronicle-sql` owns lexing, parsing, and the AST:

1. `tokenize(source) -> Vec<Token>`
2. `parse(source) -> Script` (statements + expressions)
3. Catalog-aware semantic analysis remains future work

`chronicle-db` calls `parse_sql` inside `execute` / `query` so callers see syntax errors before the still-unimplemented executor.

## Phase status

Phase 1 scaffolding and Phase 2 SQL parsing are live. Execution begins in Phase 3. See [ROADMAP.md](ROADMAP.md).
