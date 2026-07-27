//! SQL lexer, parser, AST, and semantic validation.
//!
//! Implementation begins in Phase 2.

#![forbid(unsafe_code)]

use chronicle_common::Error;

/// Placeholder until the SQL frontend is implemented.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-sql: Phase 2 pending"
}

/// Reserved hook for future parse entry points.
///
/// # Errors
///
/// Always returns [`Error::NotImplemented`] in Phase 1.
pub fn parse_placeholder(_sql: &str) -> chronicle_common::Result<()> {
    Err(Error::NotImplemented("SQL parsing"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 2"));
    }
}
