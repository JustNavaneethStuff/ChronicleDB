//! Hand-written recursive-descent statement parser with a Pratt expression parser.
//!
//! Malformed input yields [`SqlError`]; the parser never panics on user SQL.

use crate::ast::{
    Assignment, BeginStmt, BinaryOp, ColumnDef, CommitStmt, CreateIndexStmt, CreateTableStmt,
    DeleteStmt, Expr, FromClause, Ident, InsertStmt, JoinClause, JoinType, Literal, OrderBy,
    OrderDirection, RollbackStmt, Script, SelectItem, SelectStmt, Statement, TableRef, TypeName,
    UnaryOp, UpdateStmt,
};
use crate::error::SqlError;
use crate::lexer;
use crate::span::Span;
use crate::token::{Keyword, Token, TokenKind};

/// Parses a SQL script into zero or more statements.
///
/// Statements may be separated by semicolons. A trailing semicolon is optional.
///
/// # Errors
///
/// Returns lex or parse errors with source locations.
pub fn parse(source: &str) -> Result<Script, SqlError> {
    let tokens = lexer::tokenize(source)?;
    let mut parser = Parser::new(source, tokens);
    parser.parse_script()
}

/// Parses exactly one statement from `source`.
///
/// # Errors
///
/// Returns an error when lexing/parsing fails, when zero statements are present,
/// or when additional non-empty statements follow.
pub fn parse_one(source: &str) -> Result<Statement, SqlError> {
    let script = parse(source)?;
    match script.statements.as_slice() {
        [] => Err(SqlError::parse(
            source,
            Span::empty(0),
            "expected a SQL statement",
        )),
        [stmt] => Ok(stmt.clone()),
        [_, rest @ ..] => Err(SqlError::parse(
            source,
            rest[0].span(),
            "expected a single statement, found additional input",
        )),
    }
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, tokens: Vec<Token>) -> Self {
        Self {
            source,
            tokens,
            pos: 0,
        }
    }

    fn parse_script(&mut self) -> Result<Script, SqlError> {
        let mut statements = Vec::new();
        while !self.is_eof() {
            while self.eat(&TokenKind::Semicolon) {}
            if self.is_eof() {
                break;
            }
            statements.push(self.parse_statement()?);
            if !self.is_eof() {
                self.expect(&TokenKind::Semicolon, "expected `;` after statement")?;
                while self.eat(&TokenKind::Semicolon) {}
            }
        }
        Ok(Script { statements })
    }

    fn parse_statement(&mut self) -> Result<Statement, SqlError> {
        match &self.peek().kind {
            TokenKind::Keyword(Keyword::Explain) => {
                self.expect_keyword(Keyword::Explain)?;
                let inner = self.parse_statement()?;
                match &inner {
                    Statement::Select(_) => Ok(Statement::Explain(Box::new(inner))),
                    _ => Err(SqlError::parse(
                        self.source,
                        inner.span(),
                        "EXPLAIN currently supports SELECT statements only",
                    )),
                }
            }
            TokenKind::Keyword(Keyword::Create) => self.parse_create(),
            TokenKind::Keyword(Keyword::Insert) => Ok(Statement::Insert(self.parse_insert()?)),
            TokenKind::Keyword(Keyword::Select) => {
                Ok(Statement::Select(Box::new(self.parse_select()?)))
            }
            TokenKind::Keyword(Keyword::Update) => Ok(Statement::Update(self.parse_update()?)),
            TokenKind::Keyword(Keyword::Delete) => Ok(Statement::Delete(self.parse_delete()?)),
            TokenKind::Keyword(Keyword::Begin) => Ok(Statement::Begin(self.parse_begin()?)),
            TokenKind::Keyword(Keyword::Commit) => Ok(Statement::Commit(self.parse_commit()?)),
            TokenKind::Keyword(Keyword::Rollback) => {
                Ok(Statement::Rollback(self.parse_rollback()?))
            }
            _ => {
                let tok = self.peek().clone();
                Err(SqlError::parse(
                    self.source,
                    tok.span,
                    format!(
                        "expected CREATE, INSERT, SELECT, UPDATE, DELETE, EXPLAIN, BEGIN, COMMIT, or ROLLBACK statement, found {}",
                        tok.kind
                    ),
                ))
            }
        }
    }

    fn parse_begin(&mut self) -> Result<BeginStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Begin)?;
        let _ = self.eat_keyword(Keyword::Transaction);
        Ok(BeginStmt {
            span: start.merge(self.previous_span()),
        })
    }

    fn parse_commit(&mut self) -> Result<CommitStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Commit)?;
        let _ = self.eat_keyword(Keyword::Transaction);
        Ok(CommitStmt {
            span: start.merge(self.previous_span()),
        })
    }

    fn parse_rollback(&mut self) -> Result<RollbackStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Rollback)?;
        let _ = self.eat_keyword(Keyword::Transaction);
        Ok(RollbackStmt {
            span: start.merge(self.previous_span()),
        })
    }

    fn parse_create(&mut self) -> Result<Statement, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Create)?;
        if self.eat_keyword(Keyword::Unique) {
            self.expect_keyword(Keyword::Index)?;
            return Ok(Statement::CreateIndex(
                self.parse_create_index_body(start, true)?,
            ));
        }
        if self.eat_keyword(Keyword::Index) {
            return Ok(Statement::CreateIndex(
                self.parse_create_index_body(start, false)?,
            ));
        }
        self.expect_keyword(Keyword::Table)?;
        Ok(Statement::CreateTable(self.parse_create_table_body(start)?))
    }

    fn parse_create_index_body(
        &mut self,
        start: Span,
        unique: bool,
    ) -> Result<CreateIndexStmt, SqlError> {
        let name = self.expect_ident("expected index name")?;
        self.expect_keyword(Keyword::On)?;
        let table = self.expect_ident("expected table name")?;
        self.expect(&TokenKind::LeftParen, "expected `(` after table name")?;
        let column = self.expect_ident("expected column name")?;
        let end = self
            .expect(&TokenKind::RightParen, "expected `)` after column name")?
            .span;
        Ok(CreateIndexStmt {
            name,
            table,
            column,
            unique,
            span: start.merge(end),
        })
    }

    fn parse_create_table_body(&mut self, start: Span) -> Result<CreateTableStmt, SqlError> {
        let name = self.expect_ident("expected table name")?;
        self.expect(&TokenKind::LeftParen, "expected `(` after table name")?;
        let mut columns = Vec::new();
        loop {
            columns.push(self.parse_column_def()?);
            if self.eat(&TokenKind::Comma) {
                if matches!(self.peek().kind, TokenKind::RightParen) {
                    return Err(SqlError::parse(
                        self.source,
                        self.peek().span,
                        "trailing comma in column list is not allowed",
                    ));
                }
                continue;
            }
            break;
        }
        let end = self
            .expect(&TokenKind::RightParen, "expected `)` after column list")?
            .span;
        if columns.is_empty() {
            return Err(SqlError::parse(
                self.source,
                start.merge(end),
                "CREATE TABLE requires at least one column",
            ));
        }
        Ok(CreateTableStmt {
            name,
            columns,
            span: start.merge(end),
        })
    }

    fn parse_column_def(&mut self) -> Result<ColumnDef, SqlError> {
        let name = self.expect_ident("expected column name")?;
        let data_type = self.parse_type_name()?;
        let mut primary_key = false;
        let mut not_null = false;
        let mut end = self.previous_span();

        loop {
            if self.eat_keyword(Keyword::Primary) {
                self.expect_keyword(Keyword::Key)?;
                primary_key = true;
                not_null = true;
                end = self.previous_span();
                continue;
            }
            if self.eat_keyword(Keyword::Not) {
                self.expect_keyword(Keyword::Null)?;
                not_null = true;
                end = self.previous_span();
                continue;
            }
            break;
        }

        Ok(ColumnDef {
            span: name.span.merge(end),
            name,
            data_type,
            primary_key,
            not_null,
        })
    }

    fn parse_type_name(&mut self) -> Result<TypeName, SqlError> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Keyword(Keyword::Integer) => Ok(TypeName::Integer),
            TokenKind::Keyword(Keyword::Float) => Ok(TypeName::Float),
            TokenKind::Keyword(Keyword::Boolean) => Ok(TypeName::Boolean),
            TokenKind::Keyword(Keyword::Text) => Ok(TypeName::Text),
            _ => Err(SqlError::parse(
                self.source,
                tok.span,
                format!(
                    "expected column type INTEGER, FLOAT, BOOLEAN, or TEXT, found {}",
                    tok.kind
                ),
            )),
        }
    }

    fn parse_insert(&mut self) -> Result<InsertStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Insert)?;
        self.expect_keyword(Keyword::Into)?;
        let table = self.expect_ident("expected table name")?;
        let columns = if self.eat(&TokenKind::LeftParen) {
            let mut cols = Vec::new();
            loop {
                cols.push(self.expect_ident("expected column name")?);
                if self.eat(&TokenKind::Comma) {
                    continue;
                }
                break;
            }
            self.expect(&TokenKind::RightParen, "expected `)` after column list")?;
            if cols.is_empty() {
                return Err(SqlError::parse(
                    self.source,
                    table.span,
                    "INSERT column list cannot be empty",
                ));
            }
            Some(cols)
        } else {
            None
        };

        self.expect_keyword(Keyword::Values)?;
        let mut rows = Vec::new();
        loop {
            rows.push(self.parse_value_row()?);
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            break;
        }
        let end = self.previous_span();
        Ok(InsertStmt {
            table,
            columns,
            rows,
            span: start.merge(end),
        })
    }

    fn parse_value_row(&mut self) -> Result<Vec<Expr>, SqlError> {
        self.expect(&TokenKind::LeftParen, "expected `(` to start VALUES row")?;
        let mut values = Vec::new();
        if !matches!(self.peek().kind, TokenKind::RightParen) {
            loop {
                values.push(self.parse_expr()?);
                if self.eat(&TokenKind::Comma) {
                    continue;
                }
                break;
            }
        }
        self.expect(&TokenKind::RightParen, "expected `)` to end VALUES row")?;
        Ok(values)
    }

    fn parse_update(&mut self) -> Result<UpdateStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Update)?;
        let table = self.expect_ident("expected table name")?;
        self.expect_keyword(Keyword::Set)?;
        let mut assignments = Vec::new();
        loop {
            let column = self.expect_ident("expected column name")?;
            self.expect(&TokenKind::Equal, "expected `=` in SET assignment")?;
            let value = self.parse_expr()?;
            assignments.push(Assignment { column, value });
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            break;
        }
        if assignments.is_empty() {
            return Err(SqlError::parse(
                self.source,
                start,
                "UPDATE requires at least one SET assignment",
            ));
        }
        let where_clause = if self.eat_keyword(Keyword::Where) {
            Some(self.parse_expr()?)
        } else {
            None
        };
        let end = self.previous_span();
        Ok(UpdateStmt {
            table,
            assignments,
            where_clause,
            span: start.merge(end),
        })
    }

    fn parse_delete(&mut self) -> Result<DeleteStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Delete)?;
        self.expect_keyword(Keyword::From)?;
        let table = self.expect_ident("expected table name")?;
        let where_clause = if self.eat_keyword(Keyword::Where) {
            Some(self.parse_expr()?)
        } else {
            None
        };
        let end = self.previous_span();
        Ok(DeleteStmt {
            table,
            where_clause,
            span: start.merge(end),
        })
    }

    fn parse_select(&mut self) -> Result<SelectStmt, SqlError> {
        let start = self.peek().span;
        self.expect_keyword(Keyword::Select)?;
        let items = self.parse_select_items()?;
        self.expect_keyword(Keyword::From)?;
        let from = self.parse_from_clause()?;

        let where_clause = if self.eat_keyword(Keyword::Where) {
            Some(self.parse_expr()?)
        } else {
            None
        };

        let group_by = if self.eat_keyword(Keyword::Group) {
            self.expect_keyword(Keyword::By)?;
            self.parse_expr_list()?
        } else {
            Vec::new()
        };

        let order_by = if self.eat_keyword(Keyword::Order) {
            self.expect_keyword(Keyword::By)?;
            self.parse_order_by_list()?
        } else {
            Vec::new()
        };

        let limit = if self.eat_keyword(Keyword::Limit) {
            Some(self.parse_expr()?)
        } else {
            None
        };

        let offset = if self.eat_keyword(Keyword::Offset) {
            Some(self.parse_expr()?)
        } else {
            None
        };

        let end = self.previous_span();
        Ok(SelectStmt {
            items,
            from,
            where_clause,
            group_by,
            order_by,
            limit,
            offset,
            span: start.merge(end),
        })
    }

    fn parse_from_clause(&mut self) -> Result<FromClause, SqlError> {
        let base = self.parse_table_ref()?;
        let mut joins = Vec::new();
        while self.check_keyword(Keyword::Inner) || self.check_keyword(Keyword::Join) {
            if !joins.is_empty() {
                let tok = self.peek().clone();
                return Err(SqlError::parse(
                    self.source,
                    tok.span,
                    "Phase 11 supports at most one INNER JOIN",
                ));
            }
            let _ = self.eat_keyword(Keyword::Inner);
            self.expect_keyword(Keyword::Join)?;
            let right = self.parse_table_ref()?;
            self.expect_keyword(Keyword::On)?;
            let on = self.parse_expr()?;
            joins.push(JoinClause {
                join_type: JoinType::Inner,
                right,
                on,
            });
        }
        Ok(FromClause { base, joins })
    }

    fn parse_table_ref(&mut self) -> Result<TableRef, SqlError> {
        let name = self.expect_ident("expected table name")?;
        let alias = if self.eat_keyword(Keyword::As) {
            Some(self.expect_ident("expected table alias after AS")?)
        } else if self.is_bare_table_alias() {
            Some(self.expect_ident("expected table alias")?)
        } else {
            None
        };
        Ok(TableRef { name, alias })
    }

    fn is_bare_table_alias(&self) -> bool {
        // JOIN / WHERE / GROUP / ORDER are keywords, so a following Ident is an alias.
        matches!(self.peek().kind, TokenKind::Ident(_))
    }

    fn parse_expr_list(&mut self) -> Result<Vec<Expr>, SqlError> {
        let mut exprs = Vec::new();
        loop {
            exprs.push(self.parse_expr()?);
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            break;
        }
        Ok(exprs)
    }

    fn parse_function_call(&mut self, name: Ident) -> Result<Expr, SqlError> {
        let star = matches!(self.peek().kind, TokenKind::Star);
        let mut args = Vec::new();
        if star {
            self.bump();
        } else if !matches!(self.peek().kind, TokenKind::RightParen) {
            args = self.parse_expr_list()?;
        }
        self.expect(
            &TokenKind::RightParen,
            "expected `)` after function arguments",
        )?;
        let span = name.span.merge(self.previous_span());
        Ok(Expr::Call {
            name,
            args,
            star,
            span,
        })
    }

    fn parse_select_items(&mut self) -> Result<Vec<SelectItem>, SqlError> {
        let mut items = Vec::new();
        loop {
            items.push(self.parse_select_item()?);
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            break;
        }
        Ok(items)
    }

    fn parse_select_item(&mut self) -> Result<SelectItem, SqlError> {
        if matches!(self.peek().kind, TokenKind::Star) {
            let span = self.bump().span;
            return Ok(SelectItem::Wildcard { span });
        }
        let expr = self.parse_expr()?;
        let alias = if self.eat_keyword(Keyword::As) {
            Some(self.expect_ident("expected alias after AS")?)
        } else if matches!(self.peek().kind, TokenKind::Ident(_)) {
            // Bare alias without AS is common SQL; accept it.
            Some(self.expect_ident("expected alias")?)
        } else {
            None
        };
        Ok(SelectItem::Expr { expr, alias })
    }

    fn parse_order_by_list(&mut self) -> Result<Vec<OrderBy>, SqlError> {
        let mut items = Vec::new();
        loop {
            let expr = self.parse_expr()?;
            let direction = if self.eat_keyword(Keyword::Asc) {
                OrderDirection::Asc
            } else if self.eat_keyword(Keyword::Desc) {
                OrderDirection::Desc
            } else {
                OrderDirection::Asc
            };
            items.push(OrderBy { expr, direction });
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            break;
        }
        Ok(items)
    }

    // --- Pratt expression parser -------------------------------------------------

    fn parse_expr(&mut self) -> Result<Expr, SqlError> {
        self.parse_precedence(Precedence::Lowest)
    }

    fn parse_precedence(&mut self, min_prec: Precedence) -> Result<Expr, SqlError> {
        let mut left = self.parse_prefix()?;

        // `IS [NOT] NULL` binds tightly like a postfix operator.
        loop {
            if self.check_keyword(Keyword::Is) {
                left = self.parse_is_null(left)?;
                continue;
            }

            let Some(op_prec) = infix_precedence(&self.peek().kind) else {
                break;
            };
            if op_prec < min_prec {
                break;
            }
            let op_token = self.bump();
            let op = binary_op_from_token(&op_token.kind).expect("precedence implies binary op");
            let next_min = if is_right_associative(op) {
                op_prec
            } else {
                bump_precedence(op_prec)
            };
            let right = self.parse_precedence(next_min)?;
            let span = left.span().merge(right.span());
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span,
            };
        }

        Ok(left)
    }

    fn parse_prefix(&mut self) -> Result<Expr, SqlError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Integer(value) => {
                self.bump();
                Ok(Expr::Literal(Literal::Integer {
                    value,
                    span: tok.span,
                }))
            }
            TokenKind::Float(value) => {
                self.bump();
                Ok(Expr::Literal(Literal::Float {
                    value,
                    span: tok.span,
                }))
            }
            TokenKind::String(value) => {
                self.bump();
                Ok(Expr::Literal(Literal::String {
                    value,
                    span: tok.span,
                }))
            }
            TokenKind::Keyword(Keyword::Null) => {
                self.bump();
                Ok(Expr::Literal(Literal::Null { span: tok.span }))
            }
            TokenKind::Keyword(Keyword::True) => {
                self.bump();
                Ok(Expr::Literal(Literal::Boolean {
                    value: true,
                    span: tok.span,
                }))
            }
            TokenKind::Keyword(Keyword::False) => {
                self.bump();
                Ok(Expr::Literal(Literal::Boolean {
                    value: false,
                    span: tok.span,
                }))
            }
            TokenKind::Ident(name) => {
                self.bump();
                let ident = Ident::new(name, tok.span);
                if self.eat(&TokenKind::LeftParen) {
                    self.parse_function_call(ident)
                } else if self.eat(&TokenKind::Dot) {
                    let col = self.expect_ident("expected column name after `.`")?;
                    let span = ident.span.merge(col.span);
                    Ok(Expr::Qualified {
                        qualifier: ident,
                        name: col,
                        span,
                    })
                } else {
                    Ok(Expr::Ident(ident))
                }
            }
            TokenKind::Keyword(Keyword::Not) => {
                self.bump();
                let expr = self.parse_precedence(Precedence::Unary)?;
                let span = tok.span.merge(expr.span());
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                    span,
                })
            }
            TokenKind::Minus => {
                self.bump();
                let expr = self.parse_precedence(Precedence::Unary)?;
                let span = tok.span.merge(expr.span());
                Ok(Expr::Unary {
                    op: UnaryOp::Minus,
                    expr: Box::new(expr),
                    span,
                })
            }
            TokenKind::Plus => {
                self.bump();
                let expr = self.parse_precedence(Precedence::Unary)?;
                let span = tok.span.merge(expr.span());
                Ok(Expr::Unary {
                    op: UnaryOp::Plus,
                    expr: Box::new(expr),
                    span,
                })
            }
            TokenKind::LeftParen => {
                self.bump();
                let expr = self.parse_expr()?;
                self.expect(&TokenKind::RightParen, "expected `)` after expression")?;
                Ok(expr)
            }
            _ => Err(SqlError::parse(
                self.source,
                tok.span,
                format!("expected expression, found {}", tok.kind),
            )),
        }
    }

    fn parse_is_null(&mut self, expr: Expr) -> Result<Expr, SqlError> {
        self.expect_keyword(Keyword::Is)?;
        let negated = self.eat_keyword(Keyword::Not);
        self.expect_keyword(Keyword::Null)?;
        let span = expr.span().merge(self.previous_span());
        Ok(Expr::IsNull {
            expr: Box::new(expr),
            negated,
            span,
        })
    }

    // --- token helpers -----------------------------------------------------------

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn bump(&mut self) -> Token {
        let tok = self.tokens[self.pos].clone();
        if !matches!(tok.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        tok
    }

    fn previous_span(&self) -> Span {
        if self.pos == 0 {
            Span::empty(0)
        } else {
            self.tokens[self.pos - 1].span
        }
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if token_kind_eq(&self.peek().kind, kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, message: &str) -> Result<Token, SqlError> {
        if token_kind_eq(&self.peek().kind, kind) {
            Ok(self.bump())
        } else {
            let tok = self.peek().clone();
            Err(SqlError::parse(
                self.source,
                tok.span,
                format!("{message}, found {}", tok.kind),
            ))
        }
    }

    fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        if matches!(self.peek().kind, TokenKind::Keyword(k) if k == keyword) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn check_keyword(&self, keyword: Keyword) -> bool {
        matches!(self.peek().kind, TokenKind::Keyword(k) if k == keyword)
    }

    fn expect_keyword(&mut self, keyword: Keyword) -> Result<Token, SqlError> {
        if matches!(self.peek().kind, TokenKind::Keyword(k) if k == keyword) {
            Ok(self.bump())
        } else {
            let tok = self.peek().clone();
            Err(SqlError::parse(
                self.source,
                tok.span,
                format!("expected keyword {}, found {}", keyword.as_str(), tok.kind),
            ))
        }
    }

    fn expect_ident(&mut self, message: &str) -> Result<Ident, SqlError> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Ident(name) => Ok(Ident::new(name, tok.span)),
            // Allow certain keywords as identifiers when used as names (not in Phase 2 strictly).
            // Keep strict: only Ident tokens.
            other => Err(SqlError::parse(
                self.source,
                tok.span,
                format!("{message}, found {other}"),
            )),
        }
    }
}

fn token_kind_eq(actual: &TokenKind, expected: &TokenKind) -> bool {
    match (actual, expected) {
        (TokenKind::Eof, TokenKind::Eof)
        | (TokenKind::Equal, TokenKind::Equal)
        | (TokenKind::NotEqual, TokenKind::NotEqual)
        | (TokenKind::Less, TokenKind::Less)
        | (TokenKind::LessEqual, TokenKind::LessEqual)
        | (TokenKind::Greater, TokenKind::Greater)
        | (TokenKind::GreaterEqual, TokenKind::GreaterEqual)
        | (TokenKind::Plus, TokenKind::Plus)
        | (TokenKind::Minus, TokenKind::Minus)
        | (TokenKind::Star, TokenKind::Star)
        | (TokenKind::Slash, TokenKind::Slash)
        | (TokenKind::LeftParen, TokenKind::LeftParen)
        | (TokenKind::RightParen, TokenKind::RightParen)
        | (TokenKind::Comma, TokenKind::Comma)
        | (TokenKind::Semicolon, TokenKind::Semicolon)
        | (TokenKind::Dot, TokenKind::Dot) => true,
        (TokenKind::Keyword(a), TokenKind::Keyword(b)) => a == b,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Precedence {
    Lowest = 0,
    Or = 1,
    And = 2,
    Comparison = 3,
    Sum = 4,
    Product = 5,
    Unary = 6,
}

fn infix_precedence(kind: &TokenKind) -> Option<Precedence> {
    match kind {
        TokenKind::Keyword(Keyword::Or) => Some(Precedence::Or),
        TokenKind::Keyword(Keyword::And) => Some(Precedence::And),
        TokenKind::Equal
        | TokenKind::NotEqual
        | TokenKind::Less
        | TokenKind::LessEqual
        | TokenKind::Greater
        | TokenKind::GreaterEqual => Some(Precedence::Comparison),
        TokenKind::Plus | TokenKind::Minus => Some(Precedence::Sum),
        TokenKind::Star | TokenKind::Slash => Some(Precedence::Product),
        _ => None,
    }
}

fn binary_op_from_token(kind: &TokenKind) -> Option<BinaryOp> {
    match kind {
        TokenKind::Equal => Some(BinaryOp::Eq),
        TokenKind::NotEqual => Some(BinaryOp::NotEq),
        TokenKind::Less => Some(BinaryOp::Lt),
        TokenKind::LessEqual => Some(BinaryOp::LtEq),
        TokenKind::Greater => Some(BinaryOp::Gt),
        TokenKind::GreaterEqual => Some(BinaryOp::GtEq),
        TokenKind::Plus => Some(BinaryOp::Plus),
        TokenKind::Minus => Some(BinaryOp::Minus),
        TokenKind::Star => Some(BinaryOp::Multiply),
        TokenKind::Slash => Some(BinaryOp::Divide),
        TokenKind::Keyword(Keyword::And) => Some(BinaryOp::And),
        TokenKind::Keyword(Keyword::Or) => Some(BinaryOp::Or),
        _ => None,
    }
}

const fn is_right_associative(_op: BinaryOp) -> bool {
    false
}

fn bump_precedence(prec: Precedence) -> Precedence {
    match prec {
        Precedence::Lowest => Precedence::Or,
        Precedence::Or => Precedence::And,
        Precedence::And => Precedence::Comparison,
        Precedence::Comparison => Precedence::Sum,
        Precedence::Sum => Precedence::Product,
        Precedence::Product | Precedence::Unary => Precedence::Unary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_create_table() {
        let script = parse(
            "CREATE TABLE users (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                active BOOLEAN
            );",
        )
        .expect("parse");
        assert_eq!(script.statements.len(), 1);
        let Statement::CreateTable(stmt) = &script.statements[0] else {
            panic!("expected create table");
        };
        assert_eq!(stmt.name.name, "users");
        assert_eq!(stmt.columns.len(), 3);
        assert!(stmt.columns[0].primary_key);
        assert!(stmt.columns[0].not_null);
        assert!(stmt.columns[1].not_null);
        assert!(!stmt.columns[2].not_null);
        assert_eq!(stmt.columns[2].data_type, TypeName::Boolean);
    }

    #[test]
    fn parse_transaction_statements() {
        let script = parse("BEGIN TRANSACTION; COMMIT; ROLLBACK TRANSACTION;").expect("parse txn");
        assert_eq!(script.statements.len(), 3);
        assert!(matches!(script.statements[0], Statement::Begin(_)));
        assert!(matches!(script.statements[1], Statement::Commit(_)));
        assert!(matches!(script.statements[2], Statement::Rollback(_)));
    }

    #[test]
    fn parse_insert_and_select() {
        let script = parse(
            "INSERT INTO users (id, name) VALUES (1, 'Asha'), (2, 'Bea');
             SELECT id, name AS n FROM users WHERE active = true ORDER BY name DESC LIMIT 10;",
        )
        .expect("parse");
        assert_eq!(script.statements.len(), 2);
        let Statement::Insert(insert) = &script.statements[0] else {
            panic!("insert");
        };
        assert_eq!(insert.rows.len(), 2);
        let Statement::Select(select) = &script.statements[1] else {
            panic!("select");
        };
        assert_eq!(select.items.len(), 2);
        assert!(select.where_clause.is_some());
        assert_eq!(select.order_by[0].direction, OrderDirection::Desc);
        assert!(select.limit.is_some());
    }

    #[test]
    fn expression_precedence() {
        let stmt = parse_one("SELECT a + b * c FROM t").expect("parse");
        let Statement::Select(select) = stmt else {
            panic!("select");
        };
        let SelectItem::Expr { expr, .. } = &select.items[0] else {
            panic!("expr");
        };
        let Expr::Binary {
            op: BinaryOp::Plus,
            right,
            ..
        } = expr
        else {
            panic!("plus at top: {expr:?}");
        };
        assert!(matches!(
            right.as_ref(),
            Expr::Binary {
                op: BinaryOp::Multiply,
                ..
            }
        ));
    }

    #[test]
    fn parse_error_has_location() {
        let err = parse("SELECT FROM t").expect_err("bad select");
        let msg = err.to_string();
        assert!(msg.contains("expected expression") || msg.contains("found keyword FROM"));
        assert!(msg.contains(':'));
    }

    #[test]
    fn is_not_null() {
        let stmt = parse_one("SELECT * FROM t WHERE email IS NOT NULL").unwrap();
        let Statement::Select(select) = stmt else {
            panic!("select");
        };
        assert!(matches!(
            select.where_clause,
            Some(Expr::IsNull { negated: true, .. })
        ));
    }

    #[test]
    fn parse_join_group_by_and_count() {
        let stmt = parse_one(
            "SELECT o.dept, COUNT(*) AS n, SUM(o.amount)
             FROM orders o
             INNER JOIN items i ON o.id = i.order_id
             WHERE o.amount > 0
             GROUP BY o.dept
             ORDER BY n DESC
             LIMIT 5;",
        )
        .expect("parse");
        let Statement::Select(select) = stmt else {
            panic!("select");
        };
        assert_eq!(select.from.base.bind_name(), "o");
        assert_eq!(select.from.joins.len(), 1);
        assert_eq!(select.group_by.len(), 1);
        assert!(matches!(
            &select.items[1],
            SelectItem::Expr {
                expr: Expr::Call { star: true, .. },
                alias: Some(a),
            } if a.name == "n"
        ));
    }

    #[test]
    fn rejects_second_join() {
        let err = parse("SELECT * FROM a JOIN b ON a.id = b.id JOIN c ON a.id = c.id;")
            .expect_err("two joins");
        assert!(err.to_string().contains("at most one INNER JOIN"));
    }
}
