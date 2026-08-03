# ChronicleDB

ChronicleDB is an educational embedded relational database engine built from first principles in Rust. It demonstrates page-based storage, SQL parsing, query planning, B+ tree indexes, transactions, and write-ahead logging — engineered as a serious systems project with clearly documented limitations.

**This is not yet suitable for critical production data.**

## Motivation

Building a small database is one of the best ways to learn systems programming end to end: binary formats, buffer management, parsers, planners, concurrency, and recovery. ChronicleDB focuses on a coherent subset rather than cloning PostgreSQL or SQLite.

## Feature status (Phase 12)

| Area | Status |
| --- | --- |
| SQL lexer / parser | Done |
| `CREATE` / `INSERT` / `SELECT` / `UPDATE` / `DELETE` | Done |
| Aggregates / `GROUP BY` / single `INNER JOIN` | Done |
| `CREATE [UNIQUE] INDEX` + PK indexes | Done |
| Logical/physical plans + `EXPLAIN` | Done |
| Index access paths for simple predicates | Done |
| Slotted pages + file manager | Done |
| Persistent catalog + heap tables | Done |
| Buffer pool (pin/unpin, LRU, metrics) | Done |
| B+ tree indexes (unique, splits, range) | Done |
| `BEGIN` / `COMMIT` / `ROLLBACK` + table locks | Done |
| WAL + redo recovery | Done |
| Property tests + Criterion microbenchmarks | Done |

## Example (target experience)

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT,
    active BOOLEAN NOT NULL
);
INSERT INTO users VALUES (1, 'Asha', 'asha@example.com', true);
SELECT id, name FROM users WHERE active = true ORDER BY name;
```

Phase 12 adds Proptest property tests, Criterion microbenchmarks, and packaging/docs hardening.

## Architecture

```mermaid
flowchart BT
  common[chronicle-common]
  sql[chronicle-sql]
  storage[chronicle-storage]
  catalog[chronicle-catalog]
  index[chronicle-index]
  query[chronicle-query]
  txn[chronicle-transaction]
  db[chronicle-db]
  cli[chronicle-cli]

  sql --> common
  storage --> common
  catalog --> common
  index --> common
  query --> common
  query --> txn
  txn --> common
  txn --> storage
  db --> common
  db --> sql
  db --> storage
  db --> catalog
  db --> index
  db --> query
  db --> txn
  cli --> db
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for details.

## Workspace structure

```text
crates/
  chronicle-common        Shared types and errors
  chronicle-sql           Lexer, parser, AST (Phase 2+)
  chronicle-storage       Pages, files, buffer pool (Phase 4+)
  chronicle-catalog       Schema metadata (Phase 3+)
  chronicle-index         B+ trees (Phase 7+)
  chronicle-query         Planning and execution (Phase 3/8+)
  chronicle-transaction   Txns, WAL, recovery (Phase 9+)
  chronicle-db            Public library API
  chronicle-cli           `chronicle` binary
  chronicle-test-support  Test helpers
docs/                     Design documentation
examples/                 Usage examples (later)
benchmarks/               Criterion benches (later)
```

## Installation

Requires a stable Rust toolchain (1.74+).

```bash
git clone <repository-url>
cd ChronicleDB
cargo build --workspace
```

Install the CLI locally:

```bash
cargo install --path crates/chronicle-cli
```

## Usage

```bash
chronicle --help
chronicle ./data/example.db
```

Interactive shell:

```text
chronicle> CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
ok (0 row(s) affected)
chronicle> INSERT INTO users VALUES (1, 'Asha');
ok (1 row(s) affected)
chronicle> SELECT * FROM users;
id | name
---+-----
1  | Asha
1 row(s)
```

Library:

```rust
use chronicle_db::Database;

fn main() -> chronicle_db::Result<()> {
    let mut db = Database::open("./data/example.db")?;
    db.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")?;
    db.execute("INSERT INTO users VALUES (1, 'Asha');")?;
    let result = db.query("SELECT name FROM users;")?;
    println!("{} row(s)", result.len());
    db.close()?;
    Ok(())
}
```

## Tests

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo build --workspace --release
```

## Benchmarks

See [docs/BENCHMARKS.md](docs/BENCHMARKS.md). Run with `cargo bench -p chronicle-storage -p chronicle-db`.

## Supported SQL matrix

Documented in [docs/SQL_SUPPORT.md](docs/SQL_SUPPORT.md).

## Known limitations

- Optimizer is rule-based only (no cost model / statistics).
- No leaf merges on delete; no `DROP INDEX`.
- WAL redo uses full page images; no undo/CLR yet.
- Catalog must fit on a single page.
- At most one `INNER JOIN`; no outer joins, `HAVING`, or `AVG` yet.
- No `DROP TABLE` yet.
- Educational project: crates are `publish = false` (workspace install only).
- Not production-ready.

## Roadmap

See [docs/ROADMAP.md](docs/ROADMAP.md). Roadmap phases 1–12 are complete for the current teaching scope.

## License

MIT
