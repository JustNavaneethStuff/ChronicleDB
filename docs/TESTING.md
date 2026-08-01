# Testing

## Phase 1–3

- Unit tests for identifiers, `Value` equality/compatibility, and errors in `chronicle-common`
- Lexer/parser tests in `chronicle-sql`
- Catalog create/lookup and constraint tests
- Expression evaluation and end-to-end executor tests
- `Database` integration: create → insert → filtered/ordered select
- Helpers in `chronicle-test-support` using `tempfile`

## Commands

```bash
cargo test --workspace --all-features
```

Later phases add integration tests, Proptest property tests, golden files, and crash simulations.
