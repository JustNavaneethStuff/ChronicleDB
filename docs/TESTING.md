# Testing

## Commands

```bash
cargo test --workspace --all-features
cargo bench --no-run -p chronicle-storage -p chronicle-db
cargo bench -p chronicle-storage -p chronicle-db
```

## Coverage by layer

| Area | Location |
| --- | --- |
| Identifiers, `Value`, errors | `chronicle-common` (+ Proptest on `Value`) |
| Lexer / parser | `chronicle-sql` unit tests + `tests/parse_never_panics.rs` |
| Catalog / constraints | `chronicle-catalog` |
| Slotted pages, row codec, buffer pool | `chronicle-storage` (+ Proptest roundtrips) |
| B+ tree + key encoding | `chronicle-index` (+ Proptest key order) |
| Plans / joins / aggregates / txn SQL | `chronicle-query` |
| WAL / locks / recovery | `chronicle-transaction` |
| End-to-end reopen + crash-after-WAL | `chronicle-db` |
| Temp path helpers | `chronicle-test-support` |

## Property tests (Phase 12)

Proptest suites focus on invariants that example tests miss:

- `Value` NULL inequality, float bit-equality, type compatibility
- `tokenize` / `parse` accept arbitrary strings without panicking
- Row codec and slotted-page encode/decode roundtrips
- Index key encode/decode and order preservation for integers/text/bool

Helpers live in `chronicle-test-support` using `tempfile`.
