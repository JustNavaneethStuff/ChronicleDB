//! Schemas, tables, columns, and index metadata.
//!
//! An in-memory catalog arrives in Phase 3; persistence in Phase 5.

#![forbid(unsafe_code)]

use chronicle_common::Error;

/// Placeholder until the catalog is implemented.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-catalog: Phase 3 pending"
}

/// Reserved hook for future catalog lookups.
///
/// # Errors
///
/// Always returns [`Error::NotImplemented`] in Phase 1.
pub fn lookup_table_placeholder(_name: &str) -> chronicle_common::Result<()> {
    Err(Error::NotImplemented("catalog lookup"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 3"));
    }
}
