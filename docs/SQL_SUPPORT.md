# SQL support

This document tracks the ChronicleDB SQL subset. Parsing and execution status are listed separately.

## Status (Phase 3)

| Feature | Parsed | Executed |
| --- | --- | --- |
| `CREATE TABLE` | Yes | Yes (in-memory) |
| Column types `INTEGER`, `FLOAT`, `BOOLEAN`, `TEXT` | Yes | Yes |
| `PRIMARY KEY`, `NOT NULL` | Yes | Yes |
| `INSERT INTO ... VALUES` (multi-row) | Yes | Yes |
| Optional insert column list | Yes | Yes |
| `SELECT` projection (`*`, expressions, aliases) | Yes | Yes |
| `FROM` single table | Yes | Yes |
| `WHERE` with `AND` / `OR` / `NOT` / comparisons | Yes | Yes |
| `IS NULL` / `IS NOT NULL` | Yes | Yes |
| Parenthesized expressions | Yes | Yes |
| Arithmetic `+ - * /` (same numeric type) | Yes | Yes |
| `ORDER BY` / `ASC` / `DESC` | Yes | Yes |
| `LIMIT` / `OFFSET` | Yes | Yes |
| Multiple statements separated by `;` | Yes | Yes |

## Not available yet

- `DROP TABLE` / `CREATE INDEX` / `DROP INDEX`
- `UPDATE` / `DELETE`
- `BEGIN` / `COMMIT` / `ROLLBACK`
- Joins, aggregates, `GROUP BY`, `HAVING`
- Subqueries, views, window functions, CTEs
- On-disk persistence (data is lost on process exit)
- `DATE` / `TIMESTAMP` / `BLOB`

## Semantics notes

- Identifier matching is case-insensitive; display names preserve `CREATE TABLE` spelling.
- At most one `PRIMARY KEY` column per table in Phase 3.
- `WHERE` keeps only rows where the predicate is SQL `TRUE` (UNKNOWN/NULL does not match).
- Comparisons against `NULL` yield UNKNOWN.
- `ORDER BY` uses NULLS LAST for `ASC` and NULLS FIRST for `DESC`.
- No silent cross-type coercion on insert or comparison.

## Unsupported (by design for now)

Subqueries, window functions, recursive queries, stored procedures, triggers, views, and user-defined functions.
