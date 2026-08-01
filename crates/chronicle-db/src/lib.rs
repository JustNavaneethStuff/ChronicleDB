//! Public library API for ChronicleDB.
//!
//! Phase 10 adds write-ahead logging and redo recovery on open, on top of
//! Phase 9 transactions and table-level locks.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use chronicle_catalog::{load_catalog, Catalog};
use chronicle_query::{execute_statement, ExecResult};
use chronicle_sql::{parse_sql, Statement};
use chronicle_storage::{BufferPool, FileManager};
use chronicle_transaction::{recover, wal_path_for, TransactionManager, Wal};
use tracing::{debug, info};

pub use chronicle_common::{
    ColumnId, DataType, DatabaseId, Error, IndexId, PageId, RecordId, Result, SlotId, TableId,
    Value, DEFAULT_PAGE_SIZE,
};
pub use chronicle_storage::{BufferPoolMetrics, DEFAULT_BUFFER_POOL_CAPACITY};

/// Configuration used when opening a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseConfig {
    /// Fixed page size in bytes. Defaults to [`DEFAULT_PAGE_SIZE`].
    pub page_size: usize,
    /// Number of buffer-pool frames. Defaults to [`DEFAULT_BUFFER_POOL_CAPACITY`].
    pub buffer_pool_capacity: usize,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            page_size: DEFAULT_PAGE_SIZE,
            buffer_pool_capacity: DEFAULT_BUFFER_POOL_CAPACITY,
        }
    }
}

/// Result of executing a non-query or mixed statement batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatementResult {
    /// Statement completed without returning rows.
    Done {
        /// Number of rows inserted, updated, or deleted.
        rows_affected: u64,
    },
    /// Statement returned a row set.
    Rows(QueryResult),
}

/// Tabular result of a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryResult {
    /// Column names in projection order.
    pub columns: Vec<String>,
    /// Row values aligned with [`QueryResult::columns`].
    pub rows: Vec<Vec<Value>>,
}

impl QueryResult {
    /// Returns an empty result with no columns.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// Number of rows in the result.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns true when the result contains no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// An open ChronicleDB database handle backed by an on-disk page file.
#[derive(Debug)]
pub struct Database {
    path: PathBuf,
    config: DatabaseConfig,
    pool: BufferPool,
    catalog: Catalog,
    txns: TransactionManager,
    /// Catalog clone taken at the start of the open transaction (for rollback).
    catalog_snapshot: Option<Catalog>,
    wal: Wal,
    /// When true, commits stop after WAL sync (crash simulation for tests).
    crash_after_wal: bool,
}

impl Database {
    /// Opens or creates a database at `path` with default configuration.
    ///
    /// # Errors
    ///
    /// Returns configuration, I/O, or catalog load errors.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_config(path, DatabaseConfig::default())
    }

    /// Opens or creates a database at `path` with the given configuration.
    ///
    /// If the file does not exist it is created. Existing files must use the
    /// same page size as recorded in the meta page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when `config.page_size` is zero, storage
    /// errors when the file cannot be opened, or buffer-pool errors when
    /// `buffer_pool_capacity` is zero.
    pub fn open_with_config(path: impl AsRef<Path>, config: DatabaseConfig) -> Result<Self> {
        if config.page_size == 0 {
            return Err(Error::Internal(
                "page_size must be greater than zero".to_owned(),
            ));
        }

        let path = path.as_ref().to_path_buf();
        info!(
            path = %path.display(),
            page_size = config.page_size,
            buffer_pool_capacity = config.buffer_pool_capacity,
            "opening database"
        );

        let file = if path.exists() {
            let file = FileManager::open(&path)?;
            if file.page_size() != config.page_size {
                return Err(Error::Storage(format!(
                    "page_size mismatch: file has {}, open requested {}",
                    file.page_size(),
                    config.page_size
                )));
            }
            file
        } else {
            FileManager::create(&path, config.page_size)?
        };

        let mut file = file;
        let mut wal = Wal::open_or_create(wal_path_for(&path))?;
        let stats = recover(&mut file, &mut wal)?;
        if stats.committed_txns > 0 {
            info!(
                committed_txns = stats.committed_txns,
                pages_redone = stats.pages_redone,
                "WAL recovery applied committed records"
            );
        }

        let mut pool = BufferPool::new(file, config.buffer_pool_capacity)?;
        let catalog = load_catalog(&mut pool)?;
        Ok(Self {
            path,
            config,
            pool,
            catalog,
            txns: TransactionManager::new(),
            catalog_snapshot: None,
            wal,
            crash_after_wal: false,
        })
    }

    /// Test hook: when enabled, the next commit(s) sync the WAL then skip data flush.
    pub fn set_crash_after_wal_for_test(&mut self, enabled: bool) {
        self.crash_after_wal = enabled;
    }

    /// Returns the configured database path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the configuration used to open this database.
    #[must_use]
    pub fn config(&self) -> &DatabaseConfig {
        &self.config
    }

    /// Returns a snapshot of buffer-pool metrics.
    #[must_use]
    pub fn buffer_metrics(&self) -> BufferPoolMetrics {
        self.pool.metrics()
    }

    /// Returns table names in creation order.
    #[must_use]
    pub fn table_names(&self) -> Vec<String> {
        self.catalog.table_names()
    }

    /// Returns a human-readable schema for `table`, if it exists.
    #[must_use]
    pub fn table_schema(&self, table: &str) -> Option<String> {
        self.catalog
            .table(table)
            .map(chronicle_catalog::Table::schema_display)
    }

    /// Executes SQL statements (DDL/DML and SELECT).
    ///
    /// # Errors
    ///
    /// Returns parse, catalog, constraint, query, or storage errors.
    pub fn execute(&mut self, sql: &str) -> Result<StatementResult> {
        debug!(sql_len = sql.len(), "execute requested");
        let script = parse_sql(sql)?;
        if script.statements.is_empty() {
            return Err(Error::Sql("expected a SQL statement".to_owned()));
        }

        let mut last = ExecResult::Done { rows_affected: 0 };
        for statement in &script.statements {
            last = execute_statement(
                &mut self.pool,
                &mut self.catalog,
                &mut self.txns,
                &mut self.catalog_snapshot,
                &mut self.wal,
                self.crash_after_wal,
                statement,
            )?;
        }
        Ok(map_exec_result(last))
    }

    /// Executes a single `SELECT` and returns rows.
    ///
    /// # Errors
    ///
    /// Returns parse errors, rejects non-SELECT scripts, and propagates
    /// execution failures.
    pub fn query(&mut self, sql: &str) -> Result<QueryResult> {
        debug!(sql_len = sql.len(), "query requested");
        let script = parse_sql(sql)?;
        match script.statements.as_slice() {
            [] => Err(Error::Sql("expected a SQL statement".to_owned())),
            [Statement::Select(_)] => {
                match execute_statement(
                    &mut self.pool,
                    &mut self.catalog,
                    &mut self.txns,
                    &mut self.catalog_snapshot,
                    &mut self.wal,
                    self.crash_after_wal,
                    &script.statements[0],
                )? {
                    ExecResult::Rows { columns, rows } => Ok(QueryResult { columns, rows }),
                    ExecResult::Done { .. } => Err(Error::Internal(
                        "SELECT produced a non-row result".to_owned(),
                    )),
                }
            }
            [other] => Err(Error::Sql(format!(
                "query() expects a SELECT statement, found {}",
                statement_kind(other)
            ))),
            _ => Err(Error::Sql(
                "query() expects a single SELECT statement".to_owned(),
            )),
        }
    }

    /// Flushes dirty buffer frames and closes the database file.
    ///
    /// # Errors
    ///
    /// Returns I/O errors from the final sync.
    pub fn close(mut self) -> Result<()> {
        info!(path = %self.path.display(), "closing database");
        self.pool.sync()?;
        Ok(())
    }
}

fn map_exec_result(result: ExecResult) -> StatementResult {
    match result {
        ExecResult::Done { rows_affected } => StatementResult::Done { rows_affected },
        ExecResult::Rows { columns, rows } => StatementResult::Rows(QueryResult { columns, rows }),
    }
}

fn statement_kind(statement: &Statement) -> &'static str {
    match statement {
        Statement::CreateTable(_) => "CREATE TABLE",
        Statement::CreateIndex(_) => "CREATE INDEX",
        Statement::Insert(_) => "INSERT",
        Statement::Select(_) => "SELECT",
        Statement::Explain(_) => "EXPLAIN",
        Statement::Update(_) => "UPDATE",
        Statement::Delete(_) => "DELETE",
        Statement::Begin(_) => "BEGIN",
        Statement::Commit(_) => "COMMIT",
        Statement::Rollback(_) => "ROLLBACK",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronicle_test_support::temp_db_dir;

    #[test]
    fn persist_reopen_query() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("persist.cdb");
        {
            let mut db = Database::open(&path).expect("create");
            db.execute(
                "CREATE TABLE users (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL
                );",
            )
            .unwrap();
            db.execute("INSERT INTO users VALUES (1, 'Asha'), (2, 'Bea');")
                .unwrap();
            db.close().unwrap();
        }

        let mut db = Database::open(&path).expect("reopen");
        let result = db
            .query("SELECT name FROM users ORDER BY id;")
            .expect("query");
        assert_eq!(
            result.rows,
            vec![
                vec![Value::Text("Asha".into())],
                vec![Value::Text("Bea".into())],
            ]
        );
    }

    #[test]
    fn buffer_pool_records_hits_on_repeated_scan() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("hits.cdb");
        let mut db = Database::open_with_config(
            &path,
            DatabaseConfig {
                page_size: DEFAULT_PAGE_SIZE,
                buffer_pool_capacity: 8,
            },
        )
        .unwrap();
        db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();
        db.execute("INSERT INTO t VALUES (1, 'a');").unwrap();
        let _ = db.query("SELECT id FROM t;").unwrap();
        let before = db.buffer_metrics();
        let _ = db.query("SELECT id FROM t;").unwrap();
        let after = db.buffer_metrics();
        assert!(after.hits > before.hits);
    }

    #[test]
    fn update_and_delete() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("dml.cdb");
        let mut db = Database::open(&path).unwrap();
        db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();
        db.execute("INSERT INTO t VALUES (1, 'a'), (2, 'b');")
            .unwrap();
        db.execute("UPDATE t SET name = 'z' WHERE id = 1;").unwrap();
        db.execute("DELETE FROM t WHERE id = 2;").unwrap();
        let result = db.query("SELECT id, name FROM t;").unwrap();
        assert_eq!(
            result.rows,
            vec![vec![Value::Integer(1), Value::Text("z".into())]]
        );
    }

    #[test]
    fn rejects_zero_page_size() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("bad-config.db");
        let err = Database::open_with_config(
            &path,
            DatabaseConfig {
                page_size: 0,
                buffer_pool_capacity: 8,
            },
        )
        .expect_err("zero page size");
        assert!(matches!(err, Error::Internal(_)));
    }

    #[test]
    fn execute_surfaces_parse_errors() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("bad-sql.db");
        let mut db = Database::open(&path).expect("open");
        let err = db.execute("SELEKT * FROM t").expect_err("bad sql");
        assert!(matches!(err, Error::Sql(_)));
    }

    #[test]
    fn begin_rollback_discards_inserts() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("txn.cdb");
        let mut db = Database::open(&path).unwrap();
        db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();
        db.execute("BEGIN;").unwrap();
        db.execute("INSERT INTO t VALUES (1, 'a');").unwrap();
        db.execute("ROLLBACK;").unwrap();
        let result = db.query("SELECT id FROM t;").unwrap();
        assert!(result.rows.is_empty());
    }

    #[test]
    fn begin_commit_persists_inserts() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("txn-commit.cdb");
        {
            let mut db = Database::open(&path).unwrap();
            db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
                .unwrap();
            db.execute("BEGIN TRANSACTION;").unwrap();
            db.execute("INSERT INTO t VALUES (1, 'a');").unwrap();
            db.execute("COMMIT TRANSACTION;").unwrap();
            db.close().unwrap();
        }
        let mut db = Database::open(&path).unwrap();
        let result = db.query("SELECT id, name FROM t;").unwrap();
        assert_eq!(
            result.rows,
            vec![vec![Value::Integer(1), Value::Text("a".into())]]
        );
    }

    #[test]
    fn crash_after_wal_sync_recovers_on_reopen() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("crash.cdb");
        {
            let mut db = Database::open(&path).unwrap();
            db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
                .unwrap();
            db.execute("BEGIN;").unwrap();
            db.execute("INSERT INTO t VALUES (1, 'recovered');")
                .unwrap();
            db.set_crash_after_wal_for_test(true);
            db.execute("COMMIT;").unwrap();
            // Drop without close(): data pages were not flushed after WAL sync.
        }

        let mut db = Database::open(&path).unwrap();
        let result = db.query("SELECT name FROM t;").unwrap();
        assert_eq!(result.rows, vec![vec![Value::Text("recovered".into())]]);
    }
}
