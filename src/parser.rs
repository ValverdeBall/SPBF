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
        let then_value = self.parse_or()?;
        if !self.eat(&TokenKind::If) {
            return Ok(then_value);
        }
        let cond = self.parse_or()?;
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
            TokenKind::Fn => return self.parse_lambda(token.line, token.col),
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
        let first = self.parse_coalesce()?;
        let mut rest = Vec::new();
        while let Some(op) = self.compare_op() {
            self.advance();
            rest.push((op, self.parse_coalesce()?));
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

    pub fn parse_program(&mut self) -> Result<Block, Diagnostic> {
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::Eof) {
            stmts.push(self.parse_statement()?);
        }
        Ok(stmts)
    }

    fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        self.expect_newline()?;
        self.expect(TokenKind::Indent, "expected an intented block")?;
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::Dedent) && !self.check(&TokenKind::Eof) {
            stmts.push(self.parse_statement()?);
        }
        self.expect(TokenKind::Dedent, "expected the end of the block")?;
        Ok(stmts)
    }

    fn parse_statement(&mut self) -> Result<Stmt, Diagnostic> {
        match self.peek_kind().clone() {
            TokenKind::Priv => self.parse_let(),
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Match => self.parse_match(),
            TokenKind::Try => self.parse_try(),
            TokenKind::Fn if self.peek_ahead(1) != &TokenKind::LParen => self.parse_function(),
            TokenKind::Return => self.parse_return(),
            TokenKind::Throw => self.parse_throw(),
            TokenKind::Import => self.parse_import(),
            TokenKind::Break => self.parse_keyword_statement(StmtKind::Break),
            TokenKind::Continue => self.parse_keyword_statement(StmtKind::Continue),
            TokenKind::Pass => self.parse_keyword_statement(StmtKind::Pass),
            TokenKind::Indent => Err(self.error("Unexpected indentation")),
            _ => self.parse_simple(),
        }
    }

    fn parse_keyword_statement(&mut self, kind: StmtKind) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        self.expect_newline()?;
        Ok(Self::stmt_at(&start, kind))
    }

    fn parse_condition(&mut self) -> Result<Expr, Diagnostic> {
        let cond = self.parse_expression()?;
        if self.check(&TokenKind::Equal) {
            return Err(self.error("Use '==' to compare, '=' is for assignment"));
        }
        Ok(cond)
    }

    fn parse_let(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let kind = if self.eat(&TokenKind::LParen) {
            let mut names = vec![self.expect_identifier("a variable name")?];
            while self.eat(&TokenKind::Comma) {
                names.push(self.expect_identifier("a variable name")?);
            }
            self.expect(TokenKind::RParen, "expected ')' after the names")?;
            self.expect(TokenKind::Equal, "expected '=' and a value after the names")?;
            let value = self.parse_expression()?;
            StmtKind::LetMulti { names, value }
        } else {
            let name = self.expect_identifier("a varible name after 'priv'")?;
            let value = if self.eat(&TokenKind::Equal) {
                Some(self.parse_expression()?)
            } else {
                None
            };
            StmtKind::Let { name, value }
        };
        self.expect_newline()?;
        Ok(Self::stmt_at(&start, kind))
    }

    fn parse_if(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let mut branches = Vec::new();
        let cond = self.parse_condition()?;
        branches.push((cond, self.parse_block()?));
        while self.eat(&TokenKind::Elif) {
            let cond = self.parse_condition()?;
            branches.push((cond, self.parse_block()?));
        }
        let else_body = if self.eat(&TokenKind::Else) {
            Some(self.parse_block()?)
        } else {
            None
        };
        Ok(Self::stmt_at(
            &start,
            StmtKind::If {
                branches,
                else_body,
            },
        ))
    }

    fn parse_while(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let cond = self.parse_condition()?;
        let body = self.parse_block()?;
        Ok(Self::stmt_at(&start, StmtKind::While { cond, body }))
    }

    fn parse_for(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let first = self.expect_identifier("a loop variable after 'for'")?;
        if self.eat(&TokenKind::Equal) {
            let start_value = self.parse_expression()?;
            self.expect(TokenKind::Comma, "expected ',' and the end value")?;
            let stop = self.parse_expression()?;
            let step = if self.eat(&TokenKind::Comma) {
                Some(self.parse_expression()?)
            } else {
                None
            };
            let body = self.parse_block()?;
            return Ok(Self::stmt_at(
                &start,
                StmtKind::ForRange {
                    var: first,
                    start: start_value,
                    stop,
                    step,
                    body,
                },
            ));
        }
        let mut vars = vec![first];
        while self.eat(&TokenKind::Comma) {
            vars.push(self.expect_identifier("a loop variable")?);
        }
        self.expect(
            TokenKind::In,
            "expected 'in' or '=' after the loop variable",
        )?;
        let iterable = self.parse_expression()?;
        let body = self.parse_block()?;
        Ok(Self::stmt_at(
            &start,
            StmtKind::ForEach {
                vars,
                iterable,
                body,
            },
        ))
    }

    fn parse_return(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let mut values = Vec::new();
        if !self.check(&TokenKind::Newline) {
            loop {
                values.push(self.parse_expression()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect_newline()?;
        Ok(Self::stmt_at(&start, StmtKind::Return(values)))
    }

    fn parse_throw(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let value = self.parse_expression()?;
        self.expect_newline()?;
        Ok(Self::stmt_at(&start, StmtKind::Throw(value)))
    }

    fn parse_try(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let body = self.parse_block()?;
        self.expect(TokenKind::Catch, "expected 'catch' after the try block")?;
        let catch_name = self.expect_identifier("a name for the caught error")?;
        let catch_body = self.parse_block()?;
        Ok(Self::stmt_at(
            &start,
            StmtKind::Try {
                body,
                catch_name,
                catch_body,
            },
        ))
    }

    fn parse_import(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let module = self.expect_identifier("a module name after 'import'")?;
        let alias = if self.eat(&TokenKind::As) {
            Some(self.expect_identifier("a name after 'as'")?)
        } else {
            None
        };
        self.expect_newline()?;
        Ok(Self::stmt_at(&start, StmtKind::Import { module, alias }))
    }

    fn parse_lambda(&mut self, line: usize, col: usize) -> Result<Expr, Diagnostic> {
        self.advance();
        self.expect(TokenKind::LParen, "expected '(' after 'fn'")?;
        let params = self.parse_params()?;
        self.expect(TokenKind::FatArrow, "expected '=>' after the parameters")?;
        let value = self.parse_expression()?;
        let ret = Stmt {
            line: value.line,
            col: value.col,
            kind: StmtKind::Return(vec![value]),
        };
        Ok(Expr {
            kind: ExprKind::Lambda(FunctionDef {
                params,
                body: vec![ret],
            }),
            line,
            col,
        })
    }

    fn parse_function(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let name = self.expect_identifier("a function name after 'fn'")?;
        let def = self.parse_function_def()?;
        Ok(Self::stmt_at(&start, StmtKind::Function { name, def }))
    }

    fn parse_function_def(&mut self) -> Result<FunctionDef, Diagnostic> {
        self.expect(TokenKind::LParen, "expected '(' after the function name")?;
        let params = self.parse_params()?;
        let body = self.parse_block()?;
        Ok(FunctionDef { params, body })
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, Diagnostic> {
        let mut params = Vec::new();
        while !self.check(&TokenKind::RParen) {
            let name = self.expect_identifier("a parameter name")?;
            let default = if self.eat(&TokenKind::Equal) {
                Some(self.parse_expression()?)
            } else {
                None
            };
            params.push(Param { name, default });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RParen, "expected ')' after the parameters")?;
        Ok(params)
    }

    // outer option: is this an assignment at all? inner: the compound operator, if there's any, of course.
    fn assignment_op(&self) -> Option<Option<BinaryOp>> {
        Some(match self.peek_kind() {
            TokenKind::Equal => None,
            TokenKind::PlusEqual => Some(BinaryOp::Add),
            TokenKind::MinusEqual => Some(BinaryOp::Sub),
            TokenKind::StarEqual => Some(BinaryOp::Mul),
            TokenKind::SlashEqual => Some(BinaryOp::Div),
            TokenKind::BackSlashEqual => Some(BinaryOp::IntDiv),
            TokenKind::PercentEqual => Some(BinaryOp::Mod),
            TokenKind::StarStarEqual => Some(BinaryOp::Pow),
            _ => return None,
        })
    }

    fn parse_simple(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.peek().clone();
        let target = self.parse_expression()?;
        let kind = match self.assignment_op() {
            Some(op) => {
                if !matches!(target.kind, ExprKind::Ident(_) | ExprKind::Index { .. }) {
                    return Err(self.error_at(
                        target.line,
                        target.col,
                        "Can't assign to this, use a variable or an index like a[0]",
                    ));
                }
                self.advance();
                let value = self.parse_expression()?;
                StmtKind::Assign { target, op, value }
            }
            None => StmtKind::Expr(target),
        };
        self.expect_newline()?;
        Ok(Self::stmt_at(&start, kind))
    }

    fn parse_match(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        let subject = self.parse_expression()?;
        self.expect_newline()?;
        self.expect(TokenKind::Indent, "expected the match arms, indented")?;
        let mut arms = Vec::new();
        let mut else_body = None;
        while !self.check(&TokenKind::Dedent) && !self.check(&TokenKind::Eof) {
            if else_body.is_some() {
                return Err(self.error("'else ->' must be the last arm"));
            }
            if self.eat(&TokenKind::Else) {
                self.expect(TokenKind::Arrow, "expected '->' after 'else'")?;
                else_body = Some(self.parse_arm_body()?);
            } else {
                arms.push(self.parse_match_arm()?);
            }
        }
        self.expect(TokenKind::Dedent, "expected the end of the match")?;
        Ok(Self::stmt_at(
            &start,
            StmtKind::Match {
                subject,
                arms,
                else_body,
            },
        ))
    }

    fn parse_match_arm(&mut self) -> Result<MatchArm, Diagnostic> {
        let mut patterns = Vec::new();
        if !self.check(&TokenKind::If) {
            loop {
                patterns.push(self.parse_pattern()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        let guard = if self.eat(&TokenKind::If) {
            Some(self.parse_expression()?)
        } else {
            None
        };
        self.expect(TokenKind::Arrow, "expected '->' after the pattern")?;
        let body = self.parse_arm_body()?;
        Ok(MatchArm {
            patterns,
            guard,
            body,
        })
    }

    fn parse_pattern(&mut self) -> Result<Pattern, Diagnostic> {
        if self.eat(&TokenKind::In) {
            Ok(Pattern::In(self.parse_coalesce()?))
        } else {
            Ok(Pattern::Value(self.parse_coalesce()?))
        }
    }

    fn parse_arm_body(&mut self) -> Result<Block, Diagnostic> {
        if self.check(&TokenKind::Newline) {
            self.parse_block()
        } else {
            Ok(vec![self.parse_statement()?])
        }
    }
}
