//! Typed errors for ChronicleDB.
//!
//! Domain crates will grow nested error enums; the top-level [`Error`] type
//! remains the public boundary used by `chronicle-db` and the CLI.

use std::path::PathBuf;

use thiserror::Error;

/// Convenient result alias using [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

/// Top-level ChronicleDB error.
#[derive(Debug, Error)]
pub enum Error {
    /// SQL lexing, parsing, or semantic validation failure.
    #[error("SQL error: {0}")]
    Sql(String),

    /// Catalog or schema metadata failure.
    #[error("catalog error: {0}")]
    Catalog(String),

    /// Storage engine or page I/O failure.
    #[error("storage error: {0}")]
    Storage(String),

    /// Index structure failure.
    #[error("index error: {0}")]
    Index(String),

    /// Query planning or execution failure.
    #[error("query error: {0}")]
    Query(String),

    /// Transaction, locking, or recovery failure.
    #[error("transaction error: {0}")]
    Transaction(String),

    /// Constraint violation (nullability, uniqueness, type checks).
    #[error("constraint violation: {0}")]
    Constraint(String),

    /// Underlying operating-system I/O failure.
    #[error("I/O error at {path}: {source}")]
    Io {
        /// Path associated with the failure, when known.
        path: PathBuf,
        /// Source I/O error.
        #[source]
        source: std::io::Error,
    },

    /// Generic I/O failure without an associated path.
    #[error(transparent)]
    IoSimple(#[from] std::io::Error),

    /// Feature not yet implemented.
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),

    /// Internal invariant violation.
    #[error("internal error: {0}")]
    Internal(String),
}

impl Error {
    /// Creates an I/O error with an associated path.
    #[must_use]
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_implemented_displays_feature() {
        let err = Error::NotImplemented("SQL execution");
        assert_eq!(err.to_string(), "not implemented: SQL execution");
    }

    #[test]
    fn io_error_retains_path() {
        let source = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
        let err = Error::io("/tmp/demo.db", source);
        let message = err.to_string();
        assert!(message.contains("/tmp/demo.db") || message.contains("demo.db"));
    }
}
