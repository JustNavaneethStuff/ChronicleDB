//! Lexical tokens produced by the SQL lexer.

use std::fmt;

use crate::span::Span;

/// A token with its source span.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Token kind and payload.
    pub kind: TokenKind,
    /// Source span covering the token lexeme.
    pub span: Span,
}

impl Token {
    /// Creates a token.
    #[must_use]
    pub const fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}

/// Lexical token kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// End of input.
    Eof,

    /// Identifier with case-preserved spelling.
    Ident(String),

    /// Keyword (stored as the canonical uppercase spelling).
    Keyword(Keyword),

    /// Integer literal.
    Integer(i64),

    /// Floating-point literal.
    Float(f64),

    /// String literal with escapes resolved.
    String(String),

    /// `=`
    Equal,
    /// `<>` or `!=`
    NotEqual,
    /// `<`
    Less,
    /// `<=`
    LessEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterEqual,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,

    /// `(`
    LeftParen,
    /// `)`
    RightParen,
    /// `,`
    Comma,
    /// `;`
    Semicolon,
    /// `.`
    Dot,
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Eof => f.write_str("end of input"),
            Self::Ident(name) => write!(f, "identifier `{name}`"),
            Self::Keyword(kw) => write!(f, "keyword {}", kw.as_str()),
            Self::Integer(v) => write!(f, "integer {v}"),
            Self::Float(v) => write!(f, "float {v}"),
            Self::String(v) => write!(f, "string '{v}'"),
            Self::Equal => f.write_str("`=`"),
            Self::NotEqual => f.write_str("`<>`"),
            Self::Less => f.write_str("`<`"),
            Self::LessEqual => f.write_str("`<=`"),
            Self::Greater => f.write_str("`>`"),
            Self::GreaterEqual => f.write_str("`>=`"),
            Self::Plus => f.write_str("`+`"),
            Self::Minus => f.write_str("`-`"),
            Self::Star => f.write_str("`*`"),
            Self::Slash => f.write_str("`/`"),
            Self::LeftParen => f.write_str("`(`"),
            Self::RightParen => f.write_str("`)`"),
            Self::Comma => f.write_str("`,`"),
            Self::Semicolon => f.write_str("`;`"),
            Self::Dot => f.write_str("`.`"),
        }
    }
}

/// SQL keywords recognized by the lexer (case-insensitive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Keyword {
    /// `CREATE`
    Create,
    /// `TABLE`
    Table,
    /// `INSERT`
    Insert,
    /// `INTO`
    Into,
    /// `VALUES`
    Values,
    /// `SELECT`
    Select,
    /// `FROM`
    From,
    /// `WHERE`
    Where,
    /// `ORDER`
    Order,
    /// `BY`
    By,
    /// `ASC`
    Asc,
    /// `DESC`
    Desc,
    /// `LIMIT`
    Limit,
    /// `OFFSET`
    Offset,
    /// `AND`
    And,
    /// `OR`
    Or,
    /// `NOT`
    Not,
    /// `NULL`
    Null,
    /// `IS`
    Is,
    /// `PRIMARY`
    Primary,
    /// `KEY`
    Key,
    /// `INTEGER`
    Integer,
    /// `FLOAT`
    Float,
    /// `BOOLEAN`
    Boolean,
    /// `TEXT`
    Text,
    /// `TRUE`
    True,
    /// `FALSE`
    False,
    /// `AS`
    As,
    /// `UPDATE`
    Update,
    /// `SET`
    Set,
    /// `DELETE`
    Delete,
    /// `INDEX`
    Index,
    /// `UNIQUE`
    Unique,
    /// `ON`
    On,
    /// `EXPLAIN`
    Explain,
    /// `BEGIN`
    Begin,
    /// `COMMIT`
    Commit,
    /// `ROLLBACK`
    Rollback,
    /// `TRANSACTION`
    Transaction,
    /// `GROUP`
    Group,
    /// `JOIN`
    Join,
    /// `INNER`
    Inner,
}

impl Keyword {
    /// Returns the canonical uppercase spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "CREATE",
            Self::Table => "TABLE",
            Self::Insert => "INSERT",
            Self::Into => "INTO",
            Self::Values => "VALUES",
            Self::Select => "SELECT",
            Self::From => "FROM",
            Self::Where => "WHERE",
            Self::Order => "ORDER",
            Self::By => "BY",
            Self::Asc => "ASC",
            Self::Desc => "DESC",
            Self::Limit => "LIMIT",
            Self::Offset => "OFFSET",
            Self::And => "AND",
            Self::Or => "OR",
            Self::Not => "NOT",
            Self::Null => "NULL",
            Self::Is => "IS",
            Self::Primary => "PRIMARY",
            Self::Key => "KEY",
            Self::Integer => "INTEGER",
            Self::Float => "FLOAT",
            Self::Boolean => "BOOLEAN",
            Self::Text => "TEXT",
            Self::True => "TRUE",
            Self::False => "FALSE",
            Self::As => "AS",
            Self::Update => "UPDATE",
            Self::Set => "SET",
            Self::Delete => "DELETE",
            Self::Index => "INDEX",
            Self::Unique => "UNIQUE",
            Self::On => "ON",
            Self::Explain => "EXPLAIN",
            Self::Begin => "BEGIN",
            Self::Commit => "COMMIT",
            Self::Rollback => "ROLLBACK",
            Self::Transaction => "TRANSACTION",
            Self::Group => "GROUP",
            Self::Join => "JOIN",
            Self::Inner => "INNER",
        }
    }

    /// Looks up a keyword by case-insensitive spelling.
    #[must_use]
    pub fn lookup(ident: &str) -> Option<Self> {
        match ident.to_ascii_uppercase().as_str() {
            "CREATE" => Some(Self::Create),
            "TABLE" => Some(Self::Table),
            "INSERT" => Some(Self::Insert),
            "INTO" => Some(Self::Into),
            "VALUES" => Some(Self::Values),
            "SELECT" => Some(Self::Select),
            "FROM" => Some(Self::From),
            "WHERE" => Some(Self::Where),
            "ORDER" => Some(Self::Order),
            "BY" => Some(Self::By),
            "ASC" => Some(Self::Asc),
            "DESC" => Some(Self::Desc),
            "LIMIT" => Some(Self::Limit),
            "OFFSET" => Some(Self::Offset),
            "AND" => Some(Self::And),
            "OR" => Some(Self::Or),
            "NOT" => Some(Self::Not),
            "NULL" => Some(Self::Null),
            "IS" => Some(Self::Is),
            "PRIMARY" => Some(Self::Primary),
            "KEY" => Some(Self::Key),
            "INTEGER" => Some(Self::Integer),
            "FLOAT" => Some(Self::Float),
            "BOOLEAN" => Some(Self::Boolean),
            "TEXT" => Some(Self::Text),
            "TRUE" => Some(Self::True),
            "FALSE" => Some(Self::False),
            "AS" => Some(Self::As),
            "UPDATE" => Some(Self::Update),
            "SET" => Some(Self::Set),
            "DELETE" => Some(Self::Delete),
            "INDEX" => Some(Self::Index),
            "UNIQUE" => Some(Self::Unique),
            "ON" => Some(Self::On),
            "EXPLAIN" => Some(Self::Explain),
            "BEGIN" => Some(Self::Begin),
            "COMMIT" => Some(Self::Commit),
            "ROLLBACK" => Some(Self::Rollback),
            "TRANSACTION" => Some(Self::Transaction),
            "GROUP" => Some(Self::Group),
            "JOIN" => Some(Self::Join),
            "INNER" => Some(Self::Inner),
            _ => None,
        }
    }
}

impl fmt::Display for Keyword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
