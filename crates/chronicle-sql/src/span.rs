//! Source positions and spans for SQL diagnostics.

use std::fmt;

/// Zero-based byte offset into the original SQL source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ByteOffset(pub usize);

/// Line and column location (1-based for display).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Location {
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number (Unicode scalar values approximated as bytes for Phase 2).
    pub column: u32,
}

impl Location {
    /// Creates a location.
    #[must_use]
    pub const fn new(line: u32, column: u32) -> Self {
        Self { line, column }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// Inclusive-start exclusive-end byte span in the SQL source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    /// Start byte offset.
    pub start: ByteOffset,
    /// End byte offset (exclusive).
    pub end: ByteOffset,
}

impl Span {
    /// Creates a span from start/end byte offsets.
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Self {
        Self {
            start: ByteOffset(start),
            end: ByteOffset(end),
        }
    }

    /// Empty span at `offset`.
    #[must_use]
    pub const fn empty(offset: usize) -> Self {
        Self::new(offset, offset)
    }

    /// Merges two spans into the smallest covering span.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self::new(self.start.0.min(other.start.0), self.end.0.max(other.end.0))
    }

    /// Returns the start location within `source`.
    #[must_use]
    pub fn start_location(self, source: &str) -> Location {
        offset_to_location(source, self.start.0)
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start.0, self.end.0)
    }
}

/// Converts a byte offset to a 1-based line/column location.
#[must_use]
pub fn offset_to_location(source: &str, offset: usize) -> Location {
    let offset = offset.min(source.len());
    let mut line = 1_u32;
    let mut column = 1_u32;
    for ch in source[..offset].chars() {
        if ch == '\n' {
            line = line.saturating_add(1);
            column = 1;
        } else {
            column = column.saturating_add(1);
        }
    }
    Location { line, column }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_tracks_newlines() {
        let source = "a\nbc";
        assert_eq!(offset_to_location(source, 0), Location::new(1, 1));
        assert_eq!(offset_to_location(source, 2), Location::new(2, 1));
        assert_eq!(offset_to_location(source, 3), Location::new(2, 2));
    }

    #[test]
    fn span_merge_covers_both() {
        let a = Span::new(1, 3);
        let b = Span::new(5, 9);
        assert_eq!(a.merge(b), Span::new(1, 9));
    }
}
