# Testing

## Phase 1

- Unit tests for identifiers, `Value` equality/compatibility, and errors in `chronicle-common`
- Unit tests for `Database::open` / `close` and `NotImplemented` paths in `chronicle-db`
- Smoke tests in skeleton crates
- Helpers in `chronicle-test-support` using `tempfile`

## Commands

```bash
cargo test --workspace --all-features
```

Later phases add integration tests, Proptest property tests, golden files, and crash simulations.
