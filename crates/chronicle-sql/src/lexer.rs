//! Hand-written SQL lexer.
//!
//! Whitespace and comments are skipped. Keywords are matched case-insensitively;
//! identifier spelling is preserved.

use crate::error::SqlError;
use crate::span::Span;
use crate::token::{Keyword, Token, TokenKind};

/// Tokenizes `source` into a vector of tokens, including a trailing [`TokenKind::Eof`].
///
/// # Errors
///
/// Returns [`SqlError::Lex`] for unexpected characters, unterminated strings/comments,
/// or invalid numeric literals.
pub fn tokenize(source: &str) -> Result<Vec<Token>, SqlError> {
    let mut lexer = Lexer::new(source);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token()?;
        let is_eof = matches!(token.kind, TokenKind::Eof);
        tokens.push(token);
        if is_eof {
            break;
        }
    }
    Ok(tokens)
}

struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            pos: 0,
        }
    }

    fn next_token(&mut self) -> Result<Token, SqlError> {
        self.skip_trivia()?;
        let start = self.pos;
        let Some(ch) = self.peek_char() else {
            return Ok(Token::new(TokenKind::Eof, Span::empty(start)));
        };

        match ch {
            '(' => Ok(self.simple(TokenKind::LeftParen, 1)),
            ')' => Ok(self.simple(TokenKind::RightParen, 1)),
            ',' => Ok(self.simple(TokenKind::Comma, 1)),
            ';' => Ok(self.simple(TokenKind::Semicolon, 1)),
            '.' => {
                // Distinguishes `.` punctuation from float `.5` handled in number path.
                if self.peek_byte_at(1).is_some_and(|b| b.is_ascii_digit()) {
                    self.lex_number()
                } else {
                    Ok(self.simple(TokenKind::Dot, 1))
                }
            }
            '+' => Ok(self.simple(TokenKind::Plus, 1)),
            '*' => Ok(self.simple(TokenKind::Star, 1)),
            '/' => Ok(self.simple(TokenKind::Slash, 1)),
            '=' => Ok(self.simple(TokenKind::Equal, 1)),
            '!' => {
                if self.peek_byte_at(1) == Some(b'=') {
                    Ok(self.simple(TokenKind::NotEqual, 2))
                } else {
                    Err(SqlError::lex(
                        self.source,
                        Span::new(start, start + 1),
                        "unexpected character `!`; did you mean `!=`?",
                    ))
                }
            }
            '<' => {
                let second = self.peek_byte_at(1);
                if second == Some(b'=') {
                    Ok(self.simple(TokenKind::LessEqual, 2))
                } else if second == Some(b'>') {
                    Ok(self.simple(TokenKind::NotEqual, 2))
                } else {
                    Ok(self.simple(TokenKind::Less, 1))
                }
            }
            '>' => {
                if self.peek_byte_at(1) == Some(b'=') {
                    Ok(self.simple(TokenKind::GreaterEqual, 2))
                } else {
                    Ok(self.simple(TokenKind::Greater, 1))
                }
            }
            '-' => {
                // Unary/binary minus is a token; `--` comments are trivia.
                Ok(self.simple(TokenKind::Minus, 1))
            }
            '\'' => self.lex_string(),
            c if c.is_ascii_digit() => self.lex_number(),
            c if is_ident_start(c) => Ok(self.lex_ident_or_keyword()),
            c => Err(SqlError::lex(
                self.source,
                Span::new(start, start + c.len_utf8()),
                format!("unexpected character `{c}`"),
            )),
        }
    }

    fn simple(&mut self, kind: TokenKind, len: usize) -> Token {
        let start = self.pos;
        self.pos += len;
        Token::new(kind, Span::new(start, self.pos))
    }

    fn skip_trivia(&mut self) -> Result<(), SqlError> {
        loop {
            self.skip_whitespace();
            if self.starts_with("--") {
                self.skip_line_comment();
                continue;
            }
            if self.starts_with("/*") {
                self.skip_block_comment()?;
                continue;
            }
            break;
        }
        Ok(())
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch.is_whitespace() {
                self.bump_char();
            } else {
                break;
            }
        }
    }

    fn skip_line_comment(&mut self) {
        self.pos += 2;
        while let Some(ch) = self.peek_char() {
            self.bump_char();
            if ch == '\n' {
                break;
            }
        }
    }

    fn skip_block_comment(&mut self) -> Result<(), SqlError> {
        let start = self.pos;
        self.pos += 2;
        while self.pos + 1 < self.bytes.len() {
            if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                self.pos += 2;
                return Ok(());
            }
            self.pos += 1;
        }
        Err(SqlError::lex(
            self.source,
            Span::new(start, self.source.len()),
            "unterminated block comment",
        ))
    }

    fn lex_string(&mut self) -> Result<Token, SqlError> {
        let start = self.pos;
        self.pos += 1; // opening quote
        let mut value = String::new();
        while self.pos < self.bytes.len() {
            let ch = self.bump_char().expect("bounded by len check");
            if ch == '\'' {
                if self.peek_char() == Some('\'') {
                    self.bump_char();
                    value.push('\'');
                    continue;
                }
                return Ok(Token::new(
                    TokenKind::String(value),
                    Span::new(start, self.pos),
                ));
            }
            value.push(ch);
        }
        Err(SqlError::lex(
            self.source,
            Span::new(start, self.source.len()),
            "unterminated string literal",
        ))
    }

    fn lex_number(&mut self) -> Result<Token, SqlError> {
        let start = self.pos;
        let mut saw_dot = false;
        let mut saw_digit = false;

        if self.peek_char() == Some('.') {
            saw_dot = true;
            self.bump_char();
        }

        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() {
                saw_digit = true;
                self.bump_char();
            } else if ch == '.' && !saw_dot {
                saw_dot = true;
                self.bump_char();
            } else {
                break;
            }
        }

        // Optional exponent: e[+|-]?digits
        let mut saw_exponent = false;
        if matches!(self.peek_char(), Some('e' | 'E')) {
            let save = self.pos;
            self.bump_char();
            if matches!(self.peek_char(), Some('+' | '-')) {
                self.bump_char();
            }
            if self.peek_char().is_some_and(|c| c.is_ascii_digit()) {
                saw_exponent = true;
                saw_dot = true; // treat as float
                while self.peek_char().is_some_and(|c| c.is_ascii_digit()) {
                    self.bump_char();
                }
            } else {
                self.pos = save;
            }
        }

        if !saw_digit {
            return Err(SqlError::lex(
                self.source,
                Span::new(start, self.pos),
                "invalid numeric literal",
            ));
        }

        let lexeme = &self.source[start..self.pos];
        if saw_dot || saw_exponent {
            let value: f64 = lexeme.parse().map_err(|_| {
                SqlError::lex(
                    self.source,
                    Span::new(start, self.pos),
                    format!("invalid floating-point literal `{lexeme}`"),
                )
            })?;
            Ok(Token::new(
                TokenKind::Float(value),
                Span::new(start, self.pos),
            ))
        } else {
            let value: i64 = lexeme.parse().map_err(|_| {
                SqlError::lex(
                    self.source,
                    Span::new(start, self.pos),
                    format!("integer literal `{lexeme}` is out of range for INTEGER"),
                )
            })?;
            Ok(Token::new(
                TokenKind::Integer(value),
                Span::new(start, self.pos),
            ))
        }
    }

    fn lex_ident_or_keyword(&mut self) -> Token {
        let start = self.pos;
        self.bump_char();
        while let Some(ch) = self.peek_char() {
            if is_ident_continue(ch) {
                self.bump_char();
            } else {
                break;
            }
        }
        let lexeme = &self.source[start..self.pos];
        let kind = Keyword::lookup(lexeme)
            .map_or_else(|| TokenKind::Ident(lexeme.to_owned()), TokenKind::Keyword);
        Token::new(kind, Span::new(start, self.pos))
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.source[self.pos..].starts_with(prefix)
    }

    fn peek_char(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn peek_byte_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }
}

const fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

const fn is_ident_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(sql: &str) -> Vec<TokenKind> {
        tokenize(sql)
            .expect("tokenize")
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn keywords_are_case_insensitive() {
        let tokens = kinds("select From WHERE");
        assert_eq!(
            tokens,
            vec![
                TokenKind::Keyword(Keyword::Select),
                TokenKind::Keyword(Keyword::From),
                TokenKind::Keyword(Keyword::Where),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn identifiers_preserve_case() {
        let tokens = kinds("UserName");
        assert_eq!(
            tokens,
            vec![TokenKind::Ident("UserName".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn string_escape_doubled_quote() {
        let tokens = kinds("'it''s'");
        assert_eq!(
            tokens,
            vec![TokenKind::String("it's".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn unterminated_string_errors() {
        let err = tokenize("'oops").expect_err("unterminated");
        assert!(err.to_string().contains("unterminated string"));
    }

    #[test]
    fn comments_are_skipped() {
        let tokens = kinds("SELECT -- comment\n 1 /* block */ + 2");
        assert_eq!(
            tokens,
            vec![
                TokenKind::Keyword(Keyword::Select),
                TokenKind::Integer(1),
                TokenKind::Plus,
                TokenKind::Integer(2),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn numbers_and_operators() {
        let tokens = kinds("1 <> 2.5 != 3 <= 4 >= 5");
        assert!(matches!(tokens[1], TokenKind::NotEqual));
        assert!(matches!(tokens[2], TokenKind::Float(_)));
        assert!(matches!(tokens[3], TokenKind::NotEqual));
    }

    #[test]
    fn unexpected_character() {
        let err = tokenize("@").expect_err("bad char");
        assert!(err.to_string().contains("unexpected character"));
    }
}
