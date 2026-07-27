# SQL support

This document tracks the ChronicleDB SQL subset. Parsing and execution status are listed separately.

## Parsing status (Phase 2)

| Feature | Parsed | Executed |
| --- | --- | --- |
| `CREATE TABLE` | Yes | No |
| Column types `INTEGER`, `FLOAT`, `BOOLEAN`, `TEXT` | Yes | No |
| `PRIMARY KEY`, `NOT NULL` | Yes | No |
| `INSERT INTO ... VALUES` (multi-row) | Yes | No |
| Optional insert column list | Yes | No |
| `SELECT` projection (`*`, expressions, aliases) | Yes | No |
| `FROM` single table | Yes | No |
| `WHERE` with `AND` / `OR` / `NOT` / comparisons | Yes | No |
| `IS NULL` / `IS NOT NULL` | Yes | No |
| Parenthesized expressions | Yes | No |
| `ORDER BY` / `ASC` / `DESC` | Yes | No |
| `LIMIT` / `OFFSET` | Yes | No |
| Multiple statements separated by `;` | Yes | No |
| `--` and `/* */` comments | Yes | No |

## Not parsed yet

- `DROP TABLE` / `CREATE INDEX` / `DROP INDEX`
- `UPDATE` / `DELETE`
- `BEGIN` / `COMMIT` / `ROLLBACK`
- Joins, aggregates, `GROUP BY`, `HAVING`
- Subqueries, views, window functions, CTEs
- `DATE` / `TIMESTAMP` / `BLOB`

## Unsupported (by design for now)

Subqueries, window functions, recursive queries, stored procedures, triggers, views, and user-defined functions.

## Entry points

```rust
use chronicle_sql::{parse, parse_one, tokenize};

let tokens = tokenize("SELECT id FROM users;")?;
let script = parse("CREATE TABLE t (id INTEGER); SELECT * FROM t;")?;
let stmt = parse_one("INSERT INTO t VALUES (1);")?;
```

The public `Database::execute` / `Database::query` APIs parse SQL first and return `Error::Sql` on failure. Successful parses still return `Error::NotImplemented` until Phase 3 execution.
