# SQL support

## Status (Phase 6)

| Feature | Parsed | Executed | Persistent |
| --- | --- | --- | --- |
| `CREATE TABLE` | Yes | Yes | Yes |
| `INSERT` | Yes | Yes | Yes |
| `SELECT` (+ WHERE/ORDER/LIMIT) | Yes | Yes | Yes |
| `UPDATE` | Yes | Yes | Yes |
| `DELETE` | Yes | Yes | Yes |
| `PRIMARY KEY` / `NOT NULL` | Yes | Yes | Yes |

## Not available yet

- `DROP TABLE` / indexes
- Joins, aggregates, `GROUP BY`, `HAVING`
- Transactions / WAL
- Crash recovery

## Semantics notes

- Identifier matching is case-insensitive.
- At most one `PRIMARY KEY` column per table.
- `WHERE` keeps only SQL `TRUE` rows.
- Data is stored in the database file and reloaded on `Database::open`.
- Heap pages are cached in a buffer pool (default 64 frames).
