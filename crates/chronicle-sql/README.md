# chronicle-sql

SQL lexer, parser, and abstract syntax tree for ChronicleDB.

- Hand-written lexer with source spans
- Recursive-descent statements + Pratt expressions
- AST for DDL/DML, transactions, `EXPLAIN`, joins, aggregates, and `GROUP BY`
- Structured [`SqlError`](src/error.rs) diagnostics
- Property test: arbitrary input never panics the lexer/parser

Semantic analysis against the catalog is intentionally out of scope here.
