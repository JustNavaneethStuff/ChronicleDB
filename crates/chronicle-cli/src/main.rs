//! ChronicleDB interactive command-line interface.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use chronicle_db::{
    Database, DatabaseConfig, QueryResult, StatementResult, Value, DEFAULT_BUFFER_POOL_CAPACITY,
    DEFAULT_PAGE_SIZE,
};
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
                  built from first principles in Rust. The CLI opens a persistent \
                  database file with a page buffer pool."
)]
struct Args {
    /// Path to the database file.
    #[arg(default_value = "./chronicle.db")]
    path: PathBuf,

    /// Page size in bytes (must match an existing file's on-disk format).
    #[arg(long, default_value_t = DEFAULT_PAGE_SIZE)]
    page_size: usize,

    /// Number of buffer-pool frames.
    #[arg(long, default_value_t = DEFAULT_BUFFER_POOL_CAPACITY)]
    buffer_pool_capacity: usize,
}

fn init_tracing() {
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::WARN.into())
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
        buffer_pool_capacity: args.buffer_pool_capacity,
    };

    let mut database = match Database::open_with_config(&args.path, config) {
        Ok(db) => db,
        Err(err) => {
            eprintln!("error: failed to open database: {err}");
            return ExitCode::FAILURE;
        }
    };

    println!("ChronicleDB v{} (persistent)", env!("CARGO_PKG_VERSION"));
    println!("database: {}", database.path().display());
    println!("Type .help for meta-commands. End SQL with `;`.");
    println!();

    if let Err(err) = run_repl(&mut database) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }

    if let Err(err) = database.close() {
        eprintln!("error: failed to close database: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

fn run_repl(database: &mut Database) -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut buffer = String::new();

    loop {
        let prompt = if buffer.trim().is_empty() {
            "chronicle> "
        } else {
            "        -> "
        };
        write!(stdout, "{prompt}")?;
        stdout.flush()?;

        let mut line = String::new();
        let bytes = stdin.read_line(&mut line)?;
        if bytes == 0 {
            writeln!(stdout)?;
            break;
        }

        let trimmed = line.trim();
        if buffer.is_empty() && trimmed.starts_with('.') {
            if !handle_meta(database, trimmed, &mut stdout)? {
                break;
            }
            continue;
        }

        buffer.push_str(&line);
        if !buffer.contains(';') {
            continue;
        }

        let sql = std::mem::take(&mut buffer);
        let started = Instant::now();
        match database.execute(&sql) {
            Ok(result) => {
                print_statement_result(&result, &mut stdout)?;
                writeln!(
                    stdout,
                    "({:.3} ms)",
                    started.elapsed().as_secs_f64() * 1000.0
                )?;
            }
            Err(err) => writeln!(stdout, "error: {err}")?,
        }
        writeln!(stdout)?;
    }

    Ok(())
}

fn handle_meta(database: &Database, command: &str, out: &mut impl Write) -> io::Result<bool> {
    let mut parts = command.split_whitespace();
    let cmd = parts.next().unwrap_or("");
    match cmd {
        ".quit" | ".exit" => Ok(false),
        ".help" => {
            writeln!(out, "Meta-commands:")?;
            writeln!(out, "  .help              Show this help")?;
            writeln!(out, "  .tables            List tables")?;
            writeln!(out, "  .schema [table]    Show table schema")?;
            writeln!(out, "  .quit              Exit the shell")?;
            writeln!(out, "SQL:")?;
            writeln!(out, "  CREATE/INSERT/SELECT/UPDATE/DELETE (end with `;`)")?;
            writeln!(
                out,
                "Note: Phase 7 maintains B+ tree indexes for PK and CREATE INDEX."
            )?;
            Ok(true)
        }
        ".tables" => {
            let names = database.table_names();
            if names.is_empty() {
                writeln!(out, "(no tables)")?;
            } else {
                for name in names {
                    writeln!(out, "{name}")?;
                }
            }
            Ok(true)
        }
        ".schema" => {
            match parts.next() {
                None => {
                    let names = database.table_names();
                    if names.is_empty() {
                        writeln!(out, "(no tables)")?;
                    } else {
                        for name in names {
                            if let Some(schema) = database.table_schema(&name) {
                                write!(out, "{schema}")?;
                            }
                        }
                    }
                }
                Some(table) => match database.table_schema(table) {
                    Some(schema) => write!(out, "{schema}")?,
                    None => writeln!(out, "error: table `{table}` does not exist")?,
                },
            }
            Ok(true)
        }
        ".indexes" => {
            let mut any = false;
            for table_name in database.table_names() {
                if let Some(schema) = database.table_schema(&table_name) {
                    for line in schema.lines() {
                        if line.contains("INDEX ") {
                            writeln!(out, "{table_name}:{}", line.trim())?;
                            any = true;
                        }
                    }
                }
            }
            if !any {
                writeln!(out, "(no indexes)")?;
            }
            Ok(true)
        }
        other => {
            writeln!(out, "error: unknown command `{other}` (try .help)")?;
            Ok(true)
        }
    }
}

fn print_statement_result(result: &StatementResult, out: &mut impl Write) -> io::Result<()> {
    match result {
        StatementResult::Done { rows_affected } => {
            writeln!(out, "ok ({rows_affected} row(s) affected)")?;
        }
        StatementResult::Rows(query) => print_query_result(query, out)?,
    }
    Ok(())
}

fn print_query_result(result: &QueryResult, out: &mut impl Write) -> io::Result<()> {
    if result.columns.is_empty() {
        writeln!(out, "(empty projection)")?;
        return Ok(());
    }

    let mut widths: Vec<usize> = result.columns.iter().map(String::len).collect();
    let rendered: Vec<Vec<String>> = result
        .rows
        .iter()
        .map(|row| row.iter().map(display_value).collect::<Vec<_>>())
        .collect();

    for row in &rendered {
        for (idx, cell) in row.iter().enumerate() {
            widths[idx] = widths[idx].max(cell.len());
        }
    }

    write_row(out, &result.columns, &widths)?;
    write_separator(out, &widths)?;
    for row in &rendered {
        write_row(out, row, &widths)?;
    }
    writeln!(out, "{} row(s)", result.len())?;
    Ok(())
}

fn display_value(value: &Value) -> String {
    match value {
        Value::Null => "NULL".to_owned(),
        Value::Integer(v) => v.to_string(),
        Value::Float(v) => v.to_string(),
        Value::Boolean(v) => v.to_string(),
        Value::Text(v) => v.clone(),
    }
}

fn write_row(out: &mut impl Write, cells: &[String], widths: &[usize]) -> io::Result<()> {
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            write!(out, " | ")?;
        }
        write!(out, "{cell:<width$}", width = widths[idx])?;
    }
    writeln!(out)?;
    Ok(())
}

fn write_separator(out: &mut impl Write, widths: &[usize]) -> io::Result<()> {
    for (idx, width) in widths.iter().enumerate() {
        if idx > 0 {
            write!(out, "-+-")?;
        }
        write!(out, "{}", "-".repeat(*width))?;
    }
    writeln!(out)?;
    Ok(())
}
