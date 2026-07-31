# Transactions

Phase 9 implements explicit transactions and table-level locking. Write-ahead
logging and crash recovery arrive in Phase 10 — **do not claim full ACID** until
those exist and are tested.

## SQL

```sql
BEGIN;                 -- or BEGIN TRANSACTION
-- statements...
COMMIT;                -- or COMMIT TRANSACTION
-- or
ROLLBACK;              -- or ROLLBACK TRANSACTION
```

Statements outside an explicit transaction run in **autocommit**: each statement
is its own transaction (sync on success, rollback on failure).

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

## Rollback model (pre-WAL)

On `BEGIN` (or autocommit start):

1. `BufferPool::sync` so disk matches memory
2. Snapshot the in-memory `Catalog`
3. Activate pool transaction protection (dirty frames are not flushed on eviction;
   newly allocated page ids are tracked)

On `COMMIT`: flush dirty frames, `fsync`, drop the snapshot, release locks.

On `ROLLBACK` (or statement failure): restore the catalog snapshot, reload dirty
pages from disk, free pages allocated in the transaction, release locks.

## Limitations

- No WAL / no crash safety across process death mid-transaction
- Dirty pages must remain resident until commit (small pools can exhaust)
- One open transaction per `Database` handle
- Statement errors abort the whole open transaction
