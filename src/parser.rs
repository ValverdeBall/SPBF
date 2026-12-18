use crate::ast::*;
use crate::error::Diagnostic;
use crate::token::{Token, TokenKind};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Parser { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        if token.kind != TokenKind::Eof {
            self.pos += 1;
        }
        token
    }

    fn check(&self, kind: &TokenKind) -> bool {
        self.peek_kind() == kind
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        let token = self.peek();
        self.error_at(token.line, token.col, message)
    }

    fn error_at(&self, line: usize, col: usize, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            line,
            col,
            message: message.into(),
        }
    }

    fn expect(&mut self, kind: TokenKind, message: &str) -> Result<Token, Diagnostic> {
        if self.check(&kind) {
            Ok(self.advance())
        } else {
            Err(self.error(message))
        }
    }

    fn expect_identifier(&mut self, what: &str) -> Result<String, Diagnostic> {
        match self.peek_kind().clone() {
            TokenKind::Identifier(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(self.error(format!("expected {}", what))),
        }
    }

    pub fn parse_expression(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expr, Diagnostic> {
        let token = self.peek().clone();
        let kind = match token.kind {
            TokenKind::Int(text) => ExprKind::Int(text),
            TokenKind::Float(text) => ExprKind::Float(text),
            TokenKind::Str(text) => ExprKind::Str(text),
            TokenKind::True => ExprKind::Bool(true),
            TokenKind::False => ExprKind::Bool(false),
            TokenKind::Identifier(name) => ExprKind::Ident(name),
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expression()?;
                self.expect(TokenKind::RParen, "expected ')'")?;
                return Ok(inner);
            }
            TokenKind::LBracket => {
                self.advance();
                let items =
                    self.parse_list(TokenKind::RBracket, "expected ']' to close the array")?;
                return Ok(Expr {
                    kind: ExprKind::Array(items),
                    line: token.line,
                    col: token.col,
                });
            }
            TokenKind::LBrace => {
                self.advance();
                let entries = self.parse_dict_entries()?; //for future
                return Ok(Expr {
                    kind: ExprKind::Dict(entries),
                    line: token.line,
                    col: token.col,
                });
            }
            _ => return Err(self.error("expected an expression")),
        };
        self.advance();
        Ok(Expr {
            kind,
            line: token.line,
            col: token.col,
        })
    }

    fn parse_postfix(&mut self) -> Result<Expr, Diagnostic> {
        let mut expr = self.parse_primary()?;
        loop {
            let (line, col) = (expr.line, expr.col);
            let kind = if self.eat(&TokenKind::LParen) {
                let args = self.parse_list(TokenKind::RParen, "expected ')' after arguments")?;
                ExprKind::Call {
                    callee: Box::new(expr),
                    args,
                }
            } else if self.eat(&TokenKind::LBracket) {
                let index = self.parse_expression()?;
                self.expect(TokenKind::RBracket, "expected ']' after index")?;
                ExprKind::Index {
                    target: Box::new(expr),
                    index: Box::new(index),
                }
            } else if self.eat(&TokenKind::Dot) {
                let name = self.expect_identifier("a field or method name after '.'")?;
                ExprKind::Field {
                    target: Box::new(expr),
                    name,
                }
            } else {
                return Ok(expr);
            };
            expr = Expr { kind, line, col }
        }
    }

    fn parse_list(&mut self, close: TokenKind, message: &str) -> Result<Vec<Expr>, Diagnostic> {
        let mut items = Vec::new();
        while !self.check(&close) {
            items.push(self.parse_expression()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(close, message)?;
        Ok(items)
    }
}
