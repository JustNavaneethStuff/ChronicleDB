//! Lexing and parsing errors with source spans.

use thiserror::Error;

use crate::span::{offset_to_location, Span};

/// SQL frontend error.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SqlError {
    /// Lexer could not tokenize the input.
    #[error("{message} at {location}")]
    Lex {
        /// Human-readable explanation.
        message: String,
        /// Byte span of the problematic input.
        span: Span,
        /// Display location computed from the source.
        location: String,
    },

    /// Parser encountered unexpected syntax.
    #[error("{message} at {location}")]
    Parse {
        /// Human-readable explanation.
        message: String,
        /// Byte span near the failure.
        span: Span,
        /// Display location computed from the source.
        location: String,
    },
}

impl SqlError {
    /// Creates a lex error with a location derived from `source`.
    #[must_use]
    pub fn lex(source: &str, span: Span, message: impl Into<String>) -> Self {
        let loc = offset_to_location(source, span.start.0);
        Self::Lex {
            message: message.into(),
            span,
            location: loc.to_string(),
        }
    }

    /// Creates a parse error with a location derived from `source`.
    #[must_use]
    pub fn parse(source: &str, span: Span, message: impl Into<String>) -> Self {
        let loc = offset_to_location(source, span.start.0);
        Self::Parse {
            message: message.into(),
            span,
            location: loc.to_string(),
        }
    }

    /// Returns the associated span.
    #[must_use]
    pub const fn span(&self) -> Span {
        match self {
            Self::Lex { span, .. } | Self::Parse { span, .. } => *span,
        }
    }

    /// Converts into the workspace top-level error type.
    #[must_use]
    pub fn into_common(self) -> chronicle_common::Error {
        chronicle_common::Error::Sql(self.to_string())
    }
}

/// Formats a short caret-style context line for diagnostics.
#[must_use]
pub fn format_context(source: &str, span: Span) -> String {
    let loc = offset_to_location(source, span.start.0);
    let line = source
        .lines()
        .nth(loc.line.saturating_sub(1) as usize)
        .unwrap_or("");
    let col = loc.column.saturating_sub(1) as usize;
    let width = span
        .end
        .0
        .saturating_sub(span.start.0)
        .max(1)
        .min(line.len().saturating_sub(col).max(1));
    let caret = format!("{}{}", " ".repeat(col), "^".repeat(width));
    format!("{line}\n{caret}")
}
