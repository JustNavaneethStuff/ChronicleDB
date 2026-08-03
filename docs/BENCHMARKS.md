# Benchmarks

ChronicleDB ships Criterion microbenchmarks for teaching and local regression checks.
They are **not** comparisons against PostgreSQL, SQLite, or other production engines.

## Targets

| Bench | Crate | What it measures |
| --- | --- | --- |
| `slotted_insert_get_256` | `chronicle-storage` | Insert + get on a 256-byte slotted page |
| `insert_100_select_count` | `chronicle-db` | Create table, 100 inserts, `COUNT(*)` |

## Commands

```bash
# Compile benches (also used in CI)
cargo bench --no-run -p chronicle-storage -p chronicle-db

# Run locally
cargo bench -p chronicle-storage -p chronicle-db
```

Results vary by machine; treat numbers as relative signals only.
