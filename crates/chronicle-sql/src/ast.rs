//! Typed abstract syntax tree for the ChronicleDB SQL subset.
//!
//! Semantic validation against the catalog is intentionally separate and lands
//! in a later phase.

use crate::span::Span;

/// A parsed SQL script consisting of zero or more statements.
#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    /// Top-level statements in source order.
    pub statements: Vec<Statement>,
}

/// A single SQL statement.
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// `CREATE TABLE ...`
    CreateTable(CreateTableStmt),
    /// `CREATE [UNIQUE] INDEX ...`
    CreateIndex(CreateIndexStmt),
    /// `INSERT INTO ...`
    Insert(InsertStmt),
    /// `SELECT ...` (boxed to keep [`Statement`] smaller).
    Select(Box<SelectStmt>),
    /// `EXPLAIN <statement>`
    Explain(Box<Statement>),
    /// `UPDATE ...`
    Update(UpdateStmt),
    /// `DELETE FROM ...`
    Delete(DeleteStmt),
    /// `BEGIN [TRANSACTION]`
    Begin(BeginStmt),
    /// `COMMIT [TRANSACTION]`
    Commit(CommitStmt),
    /// `ROLLBACK [TRANSACTION]`
    Rollback(RollbackStmt),
}

impl Statement {
    /// Returns the source span of the statement.
    #[must_use]
    pub const fn span(&self) -> Span {
        match self {
            Self::CreateTable(s) => s.span,
            Self::CreateIndex(s) => s.span,
            Self::Insert(s) => s.span,
            Self::Select(s) => s.span,
            Self::Explain(s) => s.span(),
            Self::Update(s) => s.span,
            Self::Delete(s) => s.span,
            Self::Begin(s) => s.span,
            Self::Commit(s) => s.span,
            Self::Rollback(s) => s.span,
        }
    }
}

/// `BEGIN [TRANSACTION]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BeginStmt {
    /// Statement span.
    pub span: Span,
}

/// `COMMIT [TRANSACTION]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitStmt {
    /// Statement span.
    pub span: Span,
}

/// `ROLLBACK [TRANSACTION]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollbackStmt {
    /// Statement span.
    pub span: Span,
}

/// Identifier with preserved spelling and source span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    /// Case-preserved name.
    pub name: String,
    /// Source span.
    pub span: Span,
}

impl Ident {
    /// Creates an identifier.
    #[must_use]
    pub fn new(name: impl Into<String>, span: Span) -> Self {
        Self {
            name: name.into(),
            span,
        }
    }
}

/// `CREATE TABLE name ( columns... )`
#[derive(Debug, Clone, PartialEq)]
pub struct CreateTableStmt {
    /// Table name.
    pub name: Ident,
    /// Column definitions.
    pub columns: Vec<ColumnDef>,
    /// Statement span.
    pub span: Span,
}

/// `CREATE [UNIQUE] INDEX name ON table (column)`
#[derive(Debug, Clone, PartialEq)]
pub struct CreateIndexStmt {
    /// Index name.
    pub name: Ident,
    /// Table name.
    pub table: Ident,
    /// Indexed column name.
    pub column: Ident,
    /// Whether the index enforces uniqueness.
    pub unique: bool,
    /// Statement span.
    pub span: Span,
}

/// Column definition inside `CREATE TABLE`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDef {
    /// Column name.
    pub name: Ident,
    /// Declared SQL type.
    pub data_type: TypeName,
    /// Whether `PRIMARY KEY` was specified.
    pub primary_key: bool,
    /// Whether `NOT NULL` was specified (also implied by `PRIMARY KEY`).
    pub not_null: bool,
    /// Definition span.
    pub span: Span,
}

/// SQL type name in DDL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeName {
    /// `INTEGER`
    Integer,
    /// `FLOAT`
    Float,
    /// `BOOLEAN`
    Boolean,
    /// `TEXT`
    Text,
}

impl TypeName {
    /// Canonical SQL spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Integer => "INTEGER",
            Self::Float => "FLOAT",
            Self::Boolean => "BOOLEAN",
            Self::Text => "TEXT",
        }
    }
}

/// `INSERT INTO table [(cols)] VALUES (...), ...`
#[derive(Debug, Clone, PartialEq)]
pub struct InsertStmt {
    /// Target table.
    pub table: Ident,
    /// Optional explicit column list.
    pub columns: Option<Vec<Ident>>,
    /// One or more value rows.
    pub rows: Vec<Vec<Expr>>,
    /// Statement span.
    pub span: Span,
}

/// `UPDATE table SET ...`
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateStmt {
    /// Target table.
    pub table: Ident,
    /// Column assignments.
    pub assignments: Vec<Assignment>,
    /// Optional `WHERE` predicate.
    pub where_clause: Option<Expr>,
    /// Statement span.
    pub span: Span,
}

/// One `column = expr` assignment.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    /// Column to update.
    pub column: Ident,
    /// Replacement expression.
    pub value: Expr,
}

/// `DELETE FROM table`
#[derive(Debug, Clone, PartialEq)]
pub struct DeleteStmt {
    /// Target table.
    pub table: Ident,
    /// Optional `WHERE` predicate.
    pub where_clause: Option<Expr>,
    /// Statement span.
    pub span: Span,
}

/// `SELECT ... FROM ...`
#[derive(Debug, Clone, PartialEq)]
pub struct SelectStmt {
    /// Projection list.
    pub items: Vec<SelectItem>,
    /// Source table (single-table only in Phase 2).
    pub from: Ident,
    /// Optional `WHERE` predicate.
    pub where_clause: Option<Expr>,
    /// Optional `ORDER BY` keys.
    pub order_by: Vec<OrderBy>,
    /// Optional `LIMIT`.
    pub limit: Option<Expr>,
    /// Optional `OFFSET`.
    pub offset: Option<Expr>,
    /// Statement span.
    pub span: Span,
}

/// A select-list item.
#[derive(Debug, Clone, PartialEq)]
pub enum SelectItem {
    /// `*`
    Wildcard {
        /// Span of `*`.
        span: Span,
    },
    /// Expression with optional alias.
    Expr {
        /// Projected expression.
        expr: Expr,
        /// Optional `AS` alias.
        alias: Option<Ident>,
    },
}

/// `ORDER BY` element.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderBy {
    /// Sort key expression.
    pub expr: Expr,
    /// Sort direction.
    pub direction: OrderDirection,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OrderDirection {
    /// Ascending (default).
    #[default]
    Asc,
    /// Descending.
    Desc,
}

/// Expression node.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Literal value.
    Literal(Literal),
    /// Column or unqualified name.
    Ident(Ident),
    /// Qualified `table.column` (accepted in Phase 2 for forward compatibility).
    Qualified {
        /// Qualifier (table/alias).
        qualifier: Ident,
        /// Column name.
        name: Ident,
        /// Full span.
        span: Span,
    },
    /// Unary operator application.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        expr: Box<Expr>,
        /// Full span.
        span: Span,
    },
    /// Binary operator application.
    Binary {
        /// Left operand.
        left: Box<Expr>,
        /// Operator.
        op: BinaryOp,
        /// Right operand.
        right: Box<Expr>,
        /// Full span.
        span: Span,
    },
    /// `expr IS [NOT] NULL`
    IsNull {
        /// Subject expression.
        expr: Box<Expr>,
        /// Whether `NOT` was present.
        negated: bool,
        /// Full span.
        span: Span,
    },
}

impl Expr {
    /// Returns the expression span.
    #[must_use]
    pub const fn span(&self) -> Span {
        match self {
            Self::Literal(lit) => lit.span(),
            Self::Ident(ident) => ident.span,
            Self::Qualified { span, .. }
            | Self::Unary { span, .. }
            | Self::Binary { span, .. }
            | Self::IsNull { span, .. } => *span,
        }
    }
}

/// Literal expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    /// `NULL`
    Null {
        /// Span.
        span: Span,
    },
    /// Integer literal.
    Integer {
        /// Value.
        value: i64,
        /// Span.
        span: Span,
    },
    /// Floating-point literal.
    Float {
        /// Value.
        value: f64,
        /// Span.
        span: Span,
    },
    /// Boolean literal.
    Boolean {
        /// Value.
        value: bool,
        /// Span.
        span: Span,
    },
    /// String literal.
    String {
        /// Value.
        value: String,
        /// Span.
        span: Span,
    },
}

impl Literal {
    /// Returns the literal span.
    #[must_use]
    pub const fn span(&self) -> Span {
        match self {
            Self::Null { span }
            | Self::Integer { span, .. }
            | Self::Float { span, .. }
            | Self::Boolean { span, .. }
            | Self::String { span, .. } => *span,
        }
    }
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    /// Arithmetic negation.
    Minus,
    /// Logical `NOT`.
    Not,
    /// Unary plus.
    Plus,
}

/// Binary operators with SQL precedence handled by the Pratt parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    /// `=`
    Eq,
    /// `<>` / `!=`
    NotEq,
    /// `<`
    Lt,
    /// `<=`
    LtEq,
    /// `>`
    Gt,
    /// `>=`
    GtEq,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Multiply,
    /// `/`
    Divide,
    /// `AND`
    And,
    /// `OR`
    Or,
}
