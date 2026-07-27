//! Public library API for ChronicleDB.
//!
//! Phase 3 executes `CREATE TABLE`, `INSERT`, and `SELECT` against an in-memory
//! catalog. Persistence arrives in later phases; the database path is recorded
//! for forward compatibility.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use chronicle_catalog::Catalog;
use chronicle_query::{execute_statement, ExecResult};
use chronicle_sql::{parse_sql, Statement};
use tracing::{debug, info};

pub use chronicle_common::{
    ColumnId, DataType, DatabaseId, Error, IndexId, PageId, RecordId, Result, SlotId, TableId,
    Value, DEFAULT_PAGE_SIZE,
};

/// Configuration used when opening a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseConfig {
    /// Fixed page size in bytes. Defaults to [`DEFAULT_PAGE_SIZE`].
    pub page_size: usize,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            page_size: DEFAULT_PAGE_SIZE,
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

/// An open ChronicleDB database handle.
///
/// Phase 3 stores table data in memory. Closing the handle discards it.
#[derive(Debug)]
pub struct Database {
    path: PathBuf,
    config: DatabaseConfig,
    catalog: Catalog,
}

impl Database {
    /// Opens a database at `path` with default configuration.
    ///
    /// Phase 3 records the path and creates an empty in-memory catalog. No
    /// on-disk files are created yet.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when configuration is invalid.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_config(path, DatabaseConfig::default())
    }

    /// Opens a database at `path` with the given configuration.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when `config.page_size` is zero.
    pub fn open_with_config(path: impl AsRef<Path>, config: DatabaseConfig) -> Result<Self> {
        if config.page_size == 0 {
            return Err(Error::Internal(
                "page_size must be greater than zero".to_owned(),
            ));
        }

        let path = path.as_ref().to_path_buf();
        info!(path = %path.display(), page_size = config.page_size, "opening database");
        Ok(Self {
            path,
            config,
            catalog: Catalog::new(),
        })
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
    /// When the script contains multiple statements, each runs in order. The
    /// returned value is the result of the last statement.
    ///
    /// # Errors
    ///
    /// Returns parse, catalog, constraint, or query errors.
    pub fn execute(&mut self, sql: &str) -> Result<StatementResult> {
        debug!(sql_len = sql.len(), "execute requested");
        let script = parse_sql(sql)?;
        if script.statements.is_empty() {
            return Err(Error::Sql("expected a SQL statement".to_owned()));
        }

        let mut last = ExecResult::Done { rows_affected: 0 };
        for statement in &script.statements {
            last = execute_statement(&mut self.catalog, statement)?;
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
                match execute_statement(&mut self.catalog, &script.statements[0])? {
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

    /// Closes the database handle and drops in-memory state.
    ///
    /// # Errors
    ///
    /// Phase 3 never fails. Later phases may return flush or I/O errors.
    pub fn close(self) -> Result<()> {
        info!(path = %self.path.display(), "closing database");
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
        Statement::Insert(_) => "INSERT",
        Statement::Select(_) => "SELECT",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronicle_test_support::temp_db_dir;

    #[test]
    fn open_close_round_trip() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("phase3.db");
        let db = Database::open(&path).expect("open");
        assert_eq!(db.path(), path.as_path());
        assert_eq!(db.config().page_size, DEFAULT_PAGE_SIZE);
        db.close().expect("close");
    }

    #[test]
    fn rejects_zero_page_size() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("bad-config.db");
        let err = Database::open_with_config(&path, DatabaseConfig { page_size: 0 })
            .expect_err("zero page size");
        assert!(matches!(err, Error::Internal(_)));
    }

    #[test]
    fn end_to_end_sql() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("e2e.db");
        let mut db = Database::open(&path).expect("open");

        db.execute(
            "CREATE TABLE users (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                active BOOLEAN NOT NULL
            );",
        )
        .expect("create");

        let inserted = db
            .execute(
                "INSERT INTO users VALUES
                    (1, 'Asha', true),
                    (2, 'Bea', false),
                    (3, 'Cora', true);",
            )
            .expect("insert");
        assert!(matches!(
            inserted,
            StatementResult::Done { rows_affected: 3 }
        ));

        let result = db
            .query("SELECT name FROM users WHERE active = true ORDER BY name;")
            .expect("query");
        assert_eq!(result.columns, vec!["name".to_owned()]);
        assert_eq!(
            result.rows,
            vec![
                vec![Value::Text("Asha".into())],
                vec![Value::Text("Cora".into())],
            ]
        );

        assert_eq!(db.table_names(), vec!["users".to_owned()]);
        assert!(db.table_schema("users").unwrap().contains("PRIMARY KEY"));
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
    fn query_rejects_non_select() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("non-select.db");
        let mut db = Database::open(&path).expect("open");
        db.execute("CREATE TABLE t (id INTEGER);").unwrap();
        let err = db
            .query("INSERT INTO t VALUES (1);")
            .expect_err("not select");
        assert!(matches!(err, Error::Sql(_)));
    }

    #[test]
    fn query_result_helpers() {
        let empty = QueryResult::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
    }
}
