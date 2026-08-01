# SQL support

## Status (Phase 7)

| Feature | Parsed | Executed | Persistent |
| --- | --- | --- | --- |
| `CREATE TABLE` | Yes | Yes | Yes |
| `CREATE [UNIQUE] INDEX` | Yes | Yes | Yes |
| `INSERT` | Yes | Yes | Yes |
| `SELECT` (+ WHERE/ORDER/LIMIT) | Yes | Yes | Yes |
| `UPDATE` | Yes | Yes | Yes |
| `DELETE` | Yes | Yes | Yes |
| `PRIMARY KEY` / `NOT NULL` | Yes | Yes | Yes |

## Not available yet

- `DROP TABLE` / `DROP INDEX`
- Index-only SELECT plans / `EXPLAIN`
- Joins, aggregates, `GROUP BY`, `HAVING`
- Transactions / WAL / crash recovery

## Semantics notes

- Identifier matching is case-insensitive.
- At most one `PRIMARY KEY` column per table; a unique B+ tree (`{table}_pkey`) is created automatically.
- `CREATE INDEX` builds a single-column B+ tree and backfills existing rows.
- Unique indexes reject duplicate (and NULL) keys.
- `WHERE` keeps only SQL `TRUE` rows.
- Heap pages are cached in a buffer pool (default 64 frames).
