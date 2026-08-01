# AGENTS.md

## Cursor Cloud specific instructions

ChronicleDB is a single Rust Cargo workspace (an embedded educational SQL database). There are no external services, databases, Docker, or network servers — everything runs from the Rust toolchain against a local `.db` file. Standard commands are documented in `README.md` (Tests section) and `.github/workflows/ci.yml`.

### Toolchain gotcha (important)
The VM base image ships an older default Rust toolchain (1.83) that is **too old to build this repo**: `Cargo.lock` pins a transitive dependency (`clap_lex 1.1.0`) that requires the `edition2024` feature, which is only stabilized in Rust 1.85+. The startup update script runs `rustup default stable` (currently 1.97.x) to fix this. If you ever see a build error like ``feature `edition2024` is required``, run `rustup default stable` and rebuild. The `stable` toolchain's default profile already includes `rustfmt` and `clippy`.

### Running / testing
Run everything from the repo root (`/workspace`):
- Lint: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` (CI sets `RUSTFLAGS="-D warnings"`).
- Test: `cargo test --workspace --all-features` (in-crate unit tests; ~72 tests).
- Build: `cargo build --workspace` (debug) / `cargo build --workspace --release`.
- Run the app (interactive SQL REPL): `cargo run -p chronicle-cli -- <path-to.db>` (defaults to `./chronicle.db`). The DB file is created on open and persists to disk; end SQL statements with `;`, and use meta-commands `.tables`, `.schema [table]`, `.indexes`, `.help`, `.quit`.

To drive the REPL non-interactively, pipe SQL/meta-commands into it, e.g. `printf 'CREATE TABLE t(id INTEGER PRIMARY KEY);\n.quit\n' | cargo run -q -p chronicle-cli -- /tmp/x.db`.
