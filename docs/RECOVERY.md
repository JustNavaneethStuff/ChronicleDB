# Recovery

Phase 10 provides redo recovery from an append-only WAL.

## Commit protocol

1. Append full-page images for every dirty buffer frame
2. Append a `COMMIT` record for the transaction
3. `fsync` the WAL (**commit point**)
4. Flush dirty pages to the data file and `fsync`
5. Store the checkpoint LSN in the meta page tail and truncate the WAL

## On open

`Database::open` opens `{db}.wal` (creating it when missing), replays page images
for every transaction that has a matching `COMMIT`, ignores uncommitted tails
(and torn final records), then loads the catalog.

## Crash simulations

Integration tests use `Database::set_crash_after_wal_for_test(true)` to stop after
the WAL sync and drop the handle without a data flush. Reopening recovers the
committed pages from the WAL.

## Limitations

- Redo-only (full page images); no undo log / CLR
- Explicit `ROLLBACK` still uses the Phase 9 in-memory snapshot path
- No fuzzy checkpoints or concurrent recovery workers
