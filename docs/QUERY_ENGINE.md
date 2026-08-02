# Query engine

Phase 8 separates planning from execution; Phase 11 extends the operator set:

1. **Logical plan** — `Scan` → (`NestedLoopJoin`) → `Filter` → (`Aggregate`) → `Sort` → `Limit` → (`Project`)
2. **Physical plan** — chooses `SeqScan`, `IndexLookup`, or `IndexRange` when a
   simple equality/range predicate matches an indexed column on a single-table
   scan; residual filters remain as `Filter` operators. Joins become
   `NestedLoopJoin`; `GROUP BY` / aggregates become `Aggregate`.
3. **Volcano iterators** — each physical operator exposes `next_tuple`
4. **`EXPLAIN`** — prints logical and physical trees as text rows

Phase 9 wraps `execute_statement` with the transaction manager: table locks are
acquired before work (every table named in `FROM` / `JOIN`), autocommit syncs on
success, and explicit transactions defer durability until `COMMIT`
(see [TRANSACTIONS.md](TRANSACTIONS.md)).

### Phase 11 operators

- **`NestedLoopJoin`** — materializes the right input, probes every left×right
  pair, and keeps rows where `ON` is SQL `TRUE`. At most one inner join.
- **`Aggregate`** — hashes `GROUP BY` keys (or emits one global group) and
  computes `COUNT(*)`, `COUNT(expr)`, `SUM`, `MIN`, and `MAX`.

See `crates/chronicle-query/src/plan` and `execute.rs`.
