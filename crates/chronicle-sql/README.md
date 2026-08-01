# chronicle-sql

SQL lexer, parser, and abstract syntax tree for ChronicleDB.

## Phase 2 status

- Hand-written lexer with source spans
- Recursive-descent statements + Pratt expressions
- AST for `CREATE TABLE`, `INSERT`, and basic `SELECT`
- Structured [`SqlError`](src/error.rs) diagnostics

Semantic analysis against the catalog is intentionally out of scope here.
