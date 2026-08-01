# Query engine

Phase 8 separates planning from execution:

1. **Logical plan** — `Scan` → `Filter` → `Sort` → `Limit` → `Project`
2. **Physical plan** — chooses `SeqScan`, `IndexLookup`, or `IndexRange` when a
   simple equality/range predicate matches an indexed column; residual filters
   remain as `Filter` operators
3. **Volcano iterators** — each physical operator exposes `next_tuple`
4. **`EXPLAIN`** — prints logical and physical trees as text rows

Phase 9 wraps `execute_statement` with the transaction manager: table locks are
acquired before work, autocommit syncs on success, and explicit transactions
defer durability until `COMMIT` (see [TRANSACTIONS.md](TRANSACTIONS.md)).

See `crates/chronicle-query/src/plan` and `execute.rs`.
