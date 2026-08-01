# Transactions

Phase 9 implements explicit transactions and table-level locking. Phase 10 adds
write-ahead logging and redo recovery. Full ACID across crashes is supported for
committed transactions that reach the WAL sync point.

## SQL

```sql
BEGIN;                 -- or BEGIN TRANSACTION
-- statements...
COMMIT;                -- or COMMIT TRANSACTION
-- or
ROLLBACK;              -- or ROLLBACK TRANSACTION
```

Statements outside an explicit transaction run in **autocommit**: each statement
is its own transaction (WAL commit on success, rollback on failure).

## Locking

Locks are **table-grained**:

| Statement | Lock |
| --- | --- |
| `SELECT` / `EXPLAIN SELECT` | Shared |
| `INSERT` / `UPDATE` / `DELETE` | Exclusive |
| `CREATE TABLE` / `CREATE INDEX` | Exclusive |

Same-transaction re-acquire and Shared→Exclusive upgrade are allowed. Conflicts
with another transaction id return `Error::Transaction`.

The embedded API is single-connection today; the lock manager still enforces
conflicts so multi-connection wiring can reuse it later.

## Durability (Phase 10)

On `COMMIT` / autocommit success:

1. Log dirty page images + `COMMIT` to `{db}.wal`
2. `fsync` the WAL (commit point)
3. Flush data pages and update the checkpoint LSN
4. Truncate the WAL

On `ROLLBACK` (or statement failure): restore the catalog snapshot, reload dirty
pages from disk, free pages allocated in the transaction, release locks. No WAL
records are written for rolled-back work (images are logged only at commit).

## Limitations

- Dirty pages must remain resident until commit (small pools can exhaust)
- One open transaction per `Database` handle
- Statement errors abort the whole open transaction
- Redo uses full page images (simple, not space-optimal)
