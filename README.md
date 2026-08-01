# ChronicleDB

ChronicleDB is an educational embedded relational database engine built from first principles in Rust. It demonstrates page-based storage, SQL parsing, query planning, B+ tree indexes, transactions, and write-ahead logging — engineered as a serious systems project with clearly documented limitations.

**This is not yet suitable for critical production data.**

## Motivation

Building a small database is one of the best ways to learn systems programming end to end: binary formats, buffer management, parsers, planners, concurrency, and recovery. ChronicleDB focuses on a coherent subset rather than cloning PostgreSQL or SQLite.

## Feature status (Phase 3)

| Area | Status |
| --- | --- |
| Cargo workspace and crate boundaries | Done |
| Shared IDs, `Value`, typed errors | Done |
| Public `Database` API | Done |
| Interactive CLI REPL | Done |
| CI (fmt, Clippy, tests, release) | Done |
| SQL lexer / parser | Done |
| In-memory `CREATE` / `INSERT` / `SELECT` | Done |
| Persistent storage | Phase 4+ |
| Indexes, planner, WAL, recovery | Later phases |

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

Phase 3 executes `CREATE TABLE`, `INSERT`, and `SELECT` in memory. Data is not persisted across process restarts yet.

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
  txn --> common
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

Criterion benchmarks will be added in Phase 12. See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) (placeholder).

## Supported SQL matrix

Documented in [docs/SQL_SUPPORT.md](docs/SQL_SUPPORT.md) as features land. Phase 1: none executed.

## Known limitations

- Data is in-memory only; closing the process loses tables/rows.
- No indexes, transactions, WAL, or crash recovery yet.
- No `UPDATE` / `DELETE` / joins / aggregates yet.
- `Database::open` does not create or load on-disk files yet.
- Not crash-safe; not production-ready.

## Roadmap

See [docs/ROADMAP.md](docs/ROADMAP.md). Next: **Phase 4 — page and file storage**.

## License

MIT
