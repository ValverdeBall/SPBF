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
        let then_value = self.parse_coalesce()?;
        if !self.eat(&TokenKind::If) {
            return Ok(then_value);
        }
        let cond = self.parse_coalesce()?;
        self.expect(
            TokenKind::Else,
            "expected 'else' to finish the conditional expression",
        )?;
        let else_value = self.parse_expression()?;
        let (line, col) = (then_value.line, then_value.col);
        Ok(Expr {
            kind: ExprKind::Ternary {
                cond: Box::new(cond),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
            line,
            col,
        })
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

    fn peek_ahead(&self, offset: usize) -> &TokenKind {
        let last = self.tokens.len() - 1;
        &self.tokens[(self.pos + offset).min(last)].kind
    }

    fn expect_newline(&mut self) -> Result<(), Diagnostic> {
        self.expect(TokenKind::Newline, "expected end of line")?;
        Ok(())
    }

    fn stmt_at(start: &Token, kind: StmtKind) -> Stmt {
        Stmt {
            kind,
            line: start.line,
            col: start.col,
        }
    }

    fn binary_expr(op: BinaryOp, left: Expr, right: Expr) -> Expr {
        let (line, col) = (left.line, left.col);
        Expr {
            kind: ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            line,
            col,
        }
    }

    fn binary_level(
        &mut self,
        next: fn(&mut Self) -> Result<Expr, Diagnostic>,
        ops: &[(TokenKind, BinaryOp)],
    ) -> Result<Expr, Diagnostic> {
        let mut left = next(self)?;
        while let Some(op) = self.match_binary_op(ops) {
            let right = next(self)?;
            left = Self::binary_expr(op, left, right);
        }
        Ok(left)
    }

    fn match_binary_op(&mut self, ops: &[(TokenKind, BinaryOp)]) -> Option<BinaryOp> {
        for (kind, op) in ops {
            if self.eat(kind) {
                return Some(*op);
            }
        }
        None
    }

    fn parse_coalesce(&mut self) -> Result<Expr, Diagnostic> {
        let mut value = self.parse_additive()?;
        while self.eat(&TokenKind::QuestionQuestion) {
            let fallback = self.parse_additive()?;
            let (line, col) = (value.line, value.col);
            value = Expr {
                kind: ExprKind::Coalesce {
                    value: Box::new(value),
                    fallback: Box::new(fallback),
                },
                line,
                col,
            };
        }
        Ok(value)
    }

    fn parse_or(&mut self) -> Result<Expr, Diagnostic> {
        self.binary_level(Self::parse_and, &[(TokenKind::Or, BinaryOp::Or)])
    }

    fn parse_and(&mut self) -> Result<Expr, Diagnostic> {
        self.binary_level(Self::parse_not, &[(TokenKind::And, BinaryOp::And)])
    }

    fn parse_not(&mut self) -> Result<Expr, Diagnostic> {
        if self.check(&TokenKind::Not) || self.check(&TokenKind::Bang) {
            let token = self.advance();
            let operand = self.parse_not()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                },
                line: token.line,
                col: token.col,
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expr, Diagnostic> {
        let first = self.parse_additive()?;
        let mut rest = Vec::new();
        while let Some(op) = self.compare_op() {
            self.advance();
            rest.push((op, self.parse_additive()?));
        }
        if rest.is_empty() {
            return Ok(first);
        }
        let (line, col) = (first.line, first.col);
        Ok(Expr {
            kind: ExprKind::Compare {
                first: Box::new(first),
                rest,
            },
            line,
            col,
        })
    }

    fn compare_op(&self) -> Option<CompareOp> {
        Some(match self.peek_kind() {
            TokenKind::EqualEqual => CompareOp::Eq,
            TokenKind::BangEqual => CompareOp::Ne,
            TokenKind::Less => CompareOp::Lt,
            TokenKind::Greater => CompareOp::Gt,
            TokenKind::LessEqual => CompareOp::Le,
            TokenKind::GreaterEqual => CompareOp::Ge,
            TokenKind::In => CompareOp::In,
            _ => return None,
        })
    }

    fn parse_additive(&mut self) -> Result<Expr, Diagnostic> {
        self.binary_level(
            Self::parse_multiplicative,
            &[
                (TokenKind::Plus, BinaryOp::Add),
                (TokenKind::Minus, BinaryOp::Sub),
            ],
        )
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, Diagnostic> {
        self.binary_level(
            Self::parse_unary,
            &[
                (TokenKind::Star, BinaryOp::Mul),
                (TokenKind::Slash, BinaryOp::Div),
                (TokenKind::BackSlash, BinaryOp::IntDiv),
                (TokenKind::Percent, BinaryOp::Mod),
            ],
        )
    }

    fn parse_unary(&mut self) -> Result<Expr, Diagnostic> {
        if self.check(&TokenKind::Minus) {
            let token = self.advance();
            let operand = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                },
                line: token.line,
                col: token.col,
            });
        }
        self.parse_power()
    }

    fn parse_power(&mut self) -> Result<Expr, Diagnostic> {
        let base = self.parse_postfix()?;
        if !self.eat(&TokenKind::StarStar) {
            return Ok(base);
        }
        let exponent = self.parse_unary()?;
        Ok(Self::binary_expr(BinaryOp::Pow, base, exponent))
    }

    fn parse_dict_entries(&mut self) -> Result<Vec<(Expr, Expr)>, Diagnostic> {
        let mut entries = Vec::new();
        while !self.check(&TokenKind::RBrace) {
            let key = self.parse_dict_key()?;
            self.expect(TokenKind::Equal, "expected '=' after the key")?;
            let value = self.parse_expression()?;
            entries.push((key, value));
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RBrace, "expected '}' to close the dictionary")?;
        Ok(entries)
    }

    fn parse_dict_key(&mut self) -> Result<Expr, Diagnostic> {
        if let TokenKind::Identifier(name) = self.peek_kind().clone()
            && self.peek_ahead(1) == &TokenKind::Equal
        {
            let token = self.advance();
            return Ok(Expr {
                kind: ExprKind::Str(name),
                line: token.line,
                col: token.col,
            });
        }
        self.parse_expression()
    }
}
