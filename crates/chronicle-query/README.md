# chronicle-query

Query planning and execution for ChronicleDB.

- Logical / physical plans and volcano iterators (`EXPLAIN`)
- Index access paths for simple single-table predicates
- Nested-loop `INNER JOIN`, hash aggregates (`COUNT` / `SUM` / `MIN` / `MAX`, `GROUP BY`)
- Statement execution wrapped in table locks, autocommit, and WAL-backed commits
