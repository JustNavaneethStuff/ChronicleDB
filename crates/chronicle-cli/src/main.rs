//! ChronicleDB interactive command-line interface.
//!
//! Phase 1 ships argument parsing and a clear status message. The SQL shell
//! arrives in later phases.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use chronicle_db::{Database, DatabaseConfig, DEFAULT_PAGE_SIZE};
use clap::Parser;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::EnvFilter;

/// ChronicleDB — an educational embedded relational database engine.
#[derive(Debug, Parser)]
#[command(
    name = "chronicle",
    version,
    about = "ChronicleDB interactive shell and database utilities",
    long_about = "ChronicleDB is an educational embedded relational database \
                  built from first principles in Rust. Phase 1 provides the \
                  workspace and CLI skeleton; SQL execution arrives later."
)]
struct Args {
    /// Path to the database file.
    #[arg(default_value = "./chronicle.db")]
    path: PathBuf,

    /// Page size in bytes (must match the on-disk format once persistence lands).
    #[arg(long, default_value_t = DEFAULT_PAGE_SIZE)]
    page_size: usize,
}

fn init_tracing() {
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .from_env_lossy();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn main() -> ExitCode {
    init_tracing();
    let args = Args::parse();

    let config = DatabaseConfig {
        page_size: args.page_size,
    };

    let database = match Database::open_with_config(&args.path, config) {
        Ok(db) => db,
        Err(err) => {
            eprintln!("error: failed to open database: {err}");
            return ExitCode::FAILURE;
        }
    };

    println!("ChronicleDB v{}", env!("CARGO_PKG_VERSION"));
    println!("database: {}", database.path().display());
    println!("page size: {}", database.config().page_size);
    println!();
    println!("Phase 1: interactive SQL shell is not implemented yet.");
    println!("Use --help for available options. Next: Phase 2 (SQL lexer/parser).");

    if let Err(err) = database.close() {
        eprintln!("error: failed to close database: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
