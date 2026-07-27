//! Public library API for ChronicleDB.
//!
//! The façade opens a database path, validates SQL through the parser, and will
//! execute statements once the in-memory/storage engines are wired. Parsing
//! errors surface immediately; successful parses still return
//! [`Error::NotImplemented`] until Phase 3+.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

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
/// The handle records the path and configuration. Persistence and SQL execution
/// are added in later phases; Phase 2 validates SQL syntax on execute/query.
#[derive(Debug)]
pub struct Database {
    path: PathBuf,
    config: DatabaseConfig,
}

impl Database {
    /// Opens a database at `path` with default configuration.
    ///
    /// Phase 1 records the path and does not create or validate on-disk files.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when `page_size` would be invalid (not used
    /// for the default path). Future phases will return I/O and format errors.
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
        Ok(Self { path, config })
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

    /// Executes SQL that does not necessarily return rows.
    ///
    /// Phase 2 parses and validates syntax, then returns
    /// [`Error::NotImplemented`] because execution is not wired yet.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Sql`] for lex/parse failures, or
    /// [`Error::NotImplemented`] after a successful parse.
    pub fn execute(&self, sql: &str) -> Result<StatementResult> {
        debug!(sql_len = sql.len(), "execute requested");
        let script = parse_sql(sql)?;
        if script.statements.is_empty() {
            return Err(Error::Sql("expected a SQL statement".to_owned()));
        }
        debug!(statements = script.statements.len(), "sql parsed");
        Err(Error::NotImplemented("SQL execution"))
    }

    /// Executes a SQL query and returns rows.
    ///
    /// Phase 2 requires a single `SELECT` statement that parses successfully.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Sql`] for lex/parse failures or non-SELECT statements,
    /// or [`Error::NotImplemented`] after a successful parse.
    pub fn query(&self, sql: &str) -> Result<QueryResult> {
        debug!(sql_len = sql.len(), "query requested");
        let script = parse_sql(sql)?;
        match script.statements.as_slice() {
            [] => Err(Error::Sql("expected a SQL statement".to_owned())),
            [Statement::Select(_select)] => {
                debug!("select parsed");
                Err(Error::NotImplemented("SQL query execution"))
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

    /// Closes the database handle.
    ///
    /// # Errors
    ///
    /// Phase 1 never fails. Later phases may return flush or I/O errors.
    pub fn close(self) -> Result<()> {
        info!(path = %self.path.display(), "closing database");
        Ok(())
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
        let path = tmp.db_path("phase1.db");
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
    fn execute_parses_then_not_implemented() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("nyi.db");
        let db = Database::open(&path).expect("open");
        assert!(matches!(
            db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY);"),
            Err(Error::NotImplemented(_))
        ));
        assert!(matches!(
            db.query("SELECT id FROM t;"),
            Err(Error::NotImplemented(_))
        ));
    }

    #[test]
    fn execute_surfaces_parse_errors() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("bad-sql.db");
        let db = Database::open(&path).expect("open");
        let err = db.execute("SELEKT * FROM t").expect_err("bad sql");
        assert!(matches!(err, Error::Sql(_)));
    }

    #[test]
    fn query_rejects_non_select() {
        let tmp = temp_db_dir();
        let path = tmp.db_path("non-select.db");
        let db = Database::open(&path).expect("open");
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
