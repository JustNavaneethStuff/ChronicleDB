//! Fixtures and reusable test helpers for ChronicleDB.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// Owns a temporary directory used by storage and integration tests.
#[derive(Debug)]
pub struct TempDatabaseDir {
    dir: TempDir,
}

impl TempDatabaseDir {
    /// Creates a new temporary directory.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the system temporary directory cannot be used.
    pub fn new() -> chronicle_common::Result<Self> {
        let dir = TempDir::new()?;
        Ok(Self { dir })
    }

    /// Returns a path for a database file inside the temporary directory.
    #[must_use]
    pub fn db_path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Returns the temporary directory path.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// Builds a temporary database path retained for the lifetime of the returned directory.
///
/// Prefer keeping [`TempDatabaseDir`] in the test so cleanup remains automatic.
#[must_use]
pub fn temp_db_dir() -> TempDatabaseDir {
    TempDatabaseDir::new().expect("create temp dir for test")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_database_dir_creates_nested_path() {
        let tmp = TempDatabaseDir::new().expect("temp dir");
        let path = tmp.db_path("example.db");
        assert!(path.ends_with("example.db"));
        assert!(tmp.path().exists());
    }
}
