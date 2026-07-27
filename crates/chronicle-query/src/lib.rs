//! Logical plans, physical plans, optimizer, and execution.
//!
//! A simple in-memory executor arrives in Phase 3; full planning in Phase 8.

#![forbid(unsafe_code)]

use chronicle_common::Error;

/// Placeholder until the query engine is implemented.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-query: Phase 3/8 pending"
}

/// Reserved hook for future plan construction.
///
/// # Errors
///
/// Always returns [`Error::NotImplemented`] in Phase 1.
pub fn plan_placeholder(_sql: &str) -> chronicle_common::Result<()> {
    Err(Error::NotImplemented("query planning"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase"));
    }
}
