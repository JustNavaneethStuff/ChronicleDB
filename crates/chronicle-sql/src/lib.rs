//! SQL lexer, parser, and abstract syntax tree for ChronicleDB.
//!
//! Phase 2 provides tokenization and parsing for a practical SQL subset.
//! Catalog-dependent semantic analysis is intentionally separate and not
//! performed here.

#![forbid(unsafe_code)]

pub mod ast;
pub mod error;
pub mod lexer;
pub mod parser;
pub mod span;
pub mod token;

pub use ast::{
    Assignment, BeginStmt, BinaryOp, ColumnDef, CommitStmt, CreateIndexStmt, CreateTableStmt,
    DeleteStmt, Expr, FromClause, Ident, InsertStmt, JoinClause, JoinType, Literal, OrderBy,
    OrderDirection, RollbackStmt, Script, SelectItem, SelectStmt, Statement, TableRef, TypeName,
    UnaryOp, UpdateStmt,
};
pub use error::{format_context, SqlError};
pub use lexer::tokenize;
pub use parser::{parse, parse_one};
pub use span::{offset_to_location, ByteOffset, Location, Span};
pub use token::{Keyword, Token, TokenKind};

/// Parses SQL and maps frontend errors into [`chronicle_common::Error`].
///
/// # Errors
///
/// Returns [`chronicle_common::Error::Sql`] when lexing or parsing fails.
pub fn parse_sql(source: &str) -> chronicle_common::Result<Script> {
    parse(source).map_err(SqlError::into_common)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sql_maps_errors() {
        let err = parse_sql("!!!").expect_err("bad sql");
        assert!(matches!(err, chronicle_common::Error::Sql(_)));
    }

    #[test]
    fn empty_input_is_empty_script() {
        let script = parse("").expect("empty");
        assert!(script.statements.is_empty());
        let script = parse("-- just a comment\n;").expect("trivia");
        assert!(script.statements.is_empty());
    }

    #[test]
    fn multi_statement_script() {
        let script = parse(
            "CREATE TABLE t (id INTEGER);
             INSERT INTO t VALUES (1);
             SELECT * FROM t;",
        )
        .expect("script");
        assert_eq!(script.statements.len(), 3);
    }
}
