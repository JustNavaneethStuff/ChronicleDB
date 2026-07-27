# ChronicleDB

ChronicleDB is an educational embedded relational database engine built from first principles in Rust. It demonstrates page-based storage, SQL parsing, query planning, B+ tree indexes, transactions, and write-ahead logging — engineered as a serious systems project with clearly documented limitations.

**This is not yet suitable for critical production data.**

## Motivation

Building a small database is one of the best ways to learn systems programming end to end: binary formats, buffer management, parsers, planners, concurrency, and recovery. ChronicleDB focuses on a coherent subset rather than cloning PostgreSQL or SQLite.

## Feature status (Phase 2)

| Area | Status |
| --- | --- |
| Cargo workspace and crate boundaries | Done |
| Shared IDs, `Value`, typed errors | Done |
| Public `Database` API skeleton | Done |
| CLI with `--help` / `--version` | Done |
| CI (fmt, Clippy, tests, release) | Done |
| SQL lexer / parser (`CREATE TABLE`, `INSERT`, `SELECT`) | Done |
| In-memory execution | Phase 3 |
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

Phase 2 parses SQL in `execute` / `query` and returns `Error::Sql` on syntax errors. Successful parses still return `Error::NotImplemented` until execution lands in Phase 3.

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
chronicle --page-size 4096 ./data/example.db
```

Library (Phase 1 skeleton):

```rust
use chronicle_db::Database;

fn main() -> chronicle_db::Result<()> {
    let db = Database::open("./data/example.db")?;
    // SQL execution arrives in later phases.
    let _ = db.execute("CREATE TABLE users (id INTEGER PRIMARY KEY);");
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

- SQL is parsed but not executed yet.
- No persistence, indexes, transactions, or WAL yet.
- `Database::open` records a path only; it does not create files.
- Interactive shell is a status stub, not a REPL.
- No semantic analysis (unknown tables/columns are not diagnosed at parse time).
- Not crash-safe; not production-ready.

## Roadmap

See [docs/ROADMAP.md](docs/ROADMAP.md). Next: **Phase 3 — in-memory execution prototype**.

## License

MIT
