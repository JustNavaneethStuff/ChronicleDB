# SQL support

## Status (Phase 10)

| Feature | Parsed | Executed | Persistent |
| --- | --- | --- | --- |
| `CREATE TABLE` | Yes | Yes | Yes |
| `CREATE [UNIQUE] INDEX` | Yes | Yes | Yes |
| `INSERT` | Yes | Yes | Yes |
| `SELECT` (+ WHERE/ORDER/LIMIT) | Yes | Yes | Yes |
| `EXPLAIN SELECT` | Yes | Yes | n/a |
| `UPDATE` | Yes | Yes | Yes |
| `DELETE` | Yes | Yes | Yes |
| `PRIMARY KEY` / `NOT NULL` | Yes | Yes | Yes |
| `BEGIN` / `COMMIT` / `ROLLBACK` | Yes | Yes | Yes (on commit) |

## Not available yet

- `DROP TABLE` / `DROP INDEX`
- Cost-based optimization / statistics
- Joins, aggregates, `GROUP BY`, `HAVING`

## Semantics notes

- Identifier matching is case-insensitive.
- At most one `PRIMARY KEY` column per table; a unique B+ tree (`{table}_pkey`) is created automatically.
- `CREATE INDEX` builds a single-column B+ tree and backfills existing rows.
- Unique indexes reject duplicate (and NULL) keys.
- Equality / range predicates on indexed columns use `IndexLookup` / `IndexRange` (see `EXPLAIN`).
- `WHERE` keeps only SQL `TRUE` rows.
- Heap pages are cached in a buffer pool (default 64 frames).
- Statements outside `BEGIN`…`COMMIT` autocommit; table locks are Shared for reads and Exclusive for writes. See [TRANSACTIONS.md](TRANSACTIONS.md).
- Commits use write-ahead logging (`{db}.wal`) with redo recovery on open. See [RECOVERY.md](RECOVERY.md).
