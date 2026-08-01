# Testing

## Phase 1–2

- Unit tests for identifiers, `Value` equality/compatibility, and errors in `chronicle-common`
- Lexer token tests (keywords, strings, comments, errors)
- Parser AST tests (`CREATE TABLE`, `INSERT`, `SELECT`, precedence, `IS NULL`)
- `Database::execute` / `query` parse-then-`NotImplemented` and parse-error paths
- Helpers in `chronicle-test-support` using `tempfile`

## Commands

```bash
cargo test --workspace --all-features
```

Later phases add integration tests, Proptest property tests, golden files, and crash simulations.
