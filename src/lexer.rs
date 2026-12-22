use std::collections::VecDeque;

use crate::error::Diagnostic;
use crate::token::{Token, TokenKind};

struct OpenBracket {
    opener: char,
    closer: char,
    line: usize,
    col: usize,
}

pub struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
    start_line: usize,
    start_col: usize,
    indents: Vec<usize>,
    pending: VecDeque<Token>,
    brackets: Vec<OpenBracket>,
    at_line_start: bool,
}

impl Lexer {
    pub fn new(source: &str) -> Self {
        Lexer {
            chars: source
                .strip_prefix('\u{feff}')
                .unwrap_or(source)
                .chars()
                .collect(),
            pos: 0,
            line: 1,
            col: 1,
            start_line: 1,
            start_col: 1,
            indents: vec![0],
            pending: VecDeque::new(),
            brackets: Vec::new(),
            at_line_start: true,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn match_char(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn take_while(&mut self, out: &mut String, pred: impl Fn(char) -> bool) {
        while let Some(c) = self.peek() {
            if !pred(c) {
                break;
            }
            out.push(c);
            self.advance();
        }
    }

    fn either(&mut self, next: char, matched: TokenKind, otherwise: TokenKind) -> TokenKind {
        if self.match_char(next) {
            matched
        } else {
            otherwise
        }
    }

    fn doubled(&mut self, c: char, kind: TokenKind) -> Result<TokenKind, Diagnostic> {
        if self.match_char(c) {
            Ok(kind)
        } else {
            Err(self.error(format!("Unexpected '{}', did you mean '{}{}'", c, c, c)))
        }
    }

    fn open(&mut self, opener: char, closer: char, kind: TokenKind) -> TokenKind {
        self.brackets.push(OpenBracket {
            opener,
            closer,
            line: self.start_line,
            col: self.start_col,
        });
        kind
    }

    fn close(&mut self, closer: char, kind: TokenKind) -> Result<TokenKind, Diagnostic> {
        let Some(open) = self.brackets.pop() else {
            return Err(self.error(format!("Unmatched '{}'", closer)));
        };
        if open.closer != closer {
            return Err(self.error(format!(
                "Expected '{}' to close the '{}' from line {}:{}, found '{}'",
                open.closer, open.opener, open.line, open.col, closer
            )));
        }
        Ok(kind)
    }

    fn error_at(&self, line: usize, col: usize, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            line,
            col,
            message: message.into(),
        }
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        self.error_at(self.start_line, self.start_col, message)
    }

    fn token(&self, kind: TokenKind) -> Token {
        Token {
            kind,
            line: self.start_line,
            col: self.start_col,
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(' ') | Some('\r') => {
                    self.advance();
                }
                Some('\n') if !self.brackets.is_empty() => {
                    self.advance();
                }
                Some('/') if self.peek_next() == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.advance();
                    }
                }
                _ => break,
            }
        }
    }

    fn current_indent(&self) -> usize {
        self.indents.last().copied().unwrap_or(0)
    }

    fn line_start(&mut self) -> Result<(), Diagnostic> {
        loop {
            let mut width = 0;
            while self.peek() == Some(' ') {
                self.advance();
                width += 1;
            }
            self.start_line = self.line;
            self.start_col = self.col;

            match self.peek() {
                Some('\t') => {
                    return Err(self.error("Tabs are not allowed in indentation, use spaces"));
                }
                Some('\n') | Some('\r') => {
                    self.advance();
                    continue;
                }
                Some('/') if self.peek_next() == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.advance();
                    }
                    continue;
                }
                None => return Ok(()),
                Some(_) => {}
            }

            self.at_line_start = false;
            if width > self.current_indent() {
                self.indents.push(width);
                self.pending.push_back(self.token(TokenKind::Indent));
            } else {
                while width < self.current_indent() {
                    self.indents.pop();
                    self.pending.push_back(self.token(TokenKind::Dedent));
                }
                if width != self.current_indent() {
                    return Err(self.error("Inconsistent indentation"));
                }
            }
            return Ok(());
        }
    }

    fn end_of_file(&mut self) -> Result<Token, Diagnostic> {
        if let Some(open) = self.brackets.last() {
            return Err(self.error_at(open.line, open.col, format!("Unclosed '{}'", open.opener)));
        }
        if !self.at_line_start {
            self.at_line_start = true;
            self.pending.push_back(self.token(TokenKind::Newline));
        }
        while self.indents.len() > 1 {
            self.indents.pop();
            self.pending.push_back(self.token(TokenKind::Dedent));
        }
        Ok(self
            .pending
            .pop_front()
            .unwrap_or_else(|| self.token(TokenKind::Eof)))
    }

    fn number(&mut self, first: char) -> Result<TokenKind, Diagnostic> {
        let mut text = String::from(first);
        self.take_while(&mut text, |c| c.is_ascii_digit());

        if self.peek() == Some('.') {
            if !self.peek_next().is_some_and(|d| d.is_ascii_digit()) {
                return Err(
                    self.error("A number can't end with '.', put digits after it, or delete it")
                );
            }
            text.push('.');
            self.advance();
            self.take_while(&mut text, |c| c.is_ascii_digit());
            return Ok(TokenKind::Float(text));
        }

        Ok(TokenKind::Int(text))
    }

    fn escape(&mut self, line: usize, col: usize) -> Result<char, Diagnostic> {
        match self.advance() {
            Some('n') => Ok('\n'),
            Some('t') => Ok('\t'),
            Some('r') => Ok('\r'),
            Some('"') => Ok('"'),
            Some('\'') => Ok('\''),
            Some('\\') => Ok('\\'),
            Some('u') => self.unicode_escape(line, col),
            Some(other) => Err(self.error_at(line, col, format!("Unknown escape '\\{}'", other))),
            None => Err(self.error("Unterminated string")),
        }
    }

    fn unicode_escape(&mut self, line: usize, col: usize) -> Result<char, Diagnostic> {
        if !self.match_char('{') {
            return Err(self.error_at(line, col, "Expected '{' after '\\u'"));
        }
        let mut digits = String::new();
        self.take_while(&mut digits, |c| c.is_ascii_hexdigit());
        if !self.match_char('}') {
            return Err(self.error_at(line, col, "Expected '}' to close '\\u'"));
        }
        u32::from_str_radix(&digits, 16)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| self.error_at(line, col, "Invalid unicode code point"))
    }

    fn string(&mut self, quote: char) -> Result<TokenKind, Diagnostic> {
        let triple = self.peek() == Some(quote) && self.peek_next() == Some(quote);
        if triple {
            self.advance();
            self.advance();
        }

        let mut text = String::new();
        loop {
            let (line, col) = (self.line, self.col);
            let c = match self.advance() {
                Some(c) => c,
                None => return Err(self.error("Unterminated string, close it")),
            };

            match c {
                c if c == quote => {
                    if !triple {
                        break;
                    }
                    if self.peek() == Some(quote) && self.peek_next() == Some(quote) {
                        self.advance();
                        self.advance();
                        break;
                    }
                    text.push(c);
                }
                '\n' if !triple => return Err(self.error("Unterminated string, close it")),
                '\\' => text.push(self.escape(line, col)?),
                other => text.push(other),
            }
        }

        Ok(TokenKind::Str(text))
    }

    fn identifier(&mut self, first: char) -> TokenKind {
        let mut text = String::from(first);
        self.take_while(&mut text, |c| c.is_alphanumeric() || c == '_');

        keyword(&text).unwrap_or(TokenKind::Identifier(text))
    }

    pub fn next_token(&mut self) -> Result<Token, Diagnostic> {
        if let Some(token) = self.pending.pop_front() {
            return Ok(token);
        }

        if self.at_line_start {
            self.line_start()?;
            if let Some(token) = self.pending.pop_front() {
                return Ok(token);
            }
        }

        self.skip_trivia();
        self.start_line = self.line;
        self.start_col = self.col;

        let c = match self.advance() {
            Some(c) => c,
            None => return self.end_of_file(),
        };

        let kind = match c {
            '(' => self.open('(', ')', TokenKind::LParen),
            ')' => self.close(')', TokenKind::RParen)?,
            '[' => self.open('[', ']', TokenKind::LBracket),
            ']' => self.close(']', TokenKind::RBracket)?,
            '{' => self.open('{', '}', TokenKind::LBrace),
            '}' => self.close('}', TokenKind::RBrace)?,
            ',' => TokenKind::Comma,
            '.' => TokenKind::Dot,

            '+' => self.either('=', TokenKind::PlusEqual, TokenKind::Plus),
            '-' => {
                if self.match_char('>') {
                    TokenKind::Arrow
                } else {
                    self.either('=', TokenKind::MinusEqual, TokenKind::Minus)
                }
            }
            '/' => self.either('=', TokenKind::SlashEqual, TokenKind::Slash),
            '\\' => self.either('=', TokenKind::BackSlashEqual, TokenKind::BackSlash),
            '%' => self.either('=', TokenKind::PercentEqual, TokenKind::Percent),
            '=' => {
                if self.match_char('=') {
                    TokenKind::EqualEqual
                } else if self.match_char('>') {
                    TokenKind::FatArrow
                } else {
                    TokenKind::Equal
                }
            }
            '!' => self.either('=', TokenKind::BangEqual, TokenKind::Bang),
            '<' => self.either('=', TokenKind::LessEqual, TokenKind::Less),
            '>' => self.either('=', TokenKind::GreaterEqual, TokenKind::Greater),

            '*' => {
                if self.match_char('*') {
                    self.either('=', TokenKind::StarStarEqual, TokenKind::StarStar)
                } else {
                    self.either('=', TokenKind::StarEqual, TokenKind::Star)
                }
            }

            '?' => self.doubled('?', TokenKind::QuestionQuestion)?,
            '&' => self.doubled('&', TokenKind::And)?,
            '|' => self.doubled('|', TokenKind::Or)?,

            '\n' => {
                self.at_line_start = true;
                TokenKind::Newline
            }
            '\t' => return Err(self.error("Tabs are not allowed, use spaces")),
            '"' | '\'' => self.string(c)?,
            d if d.is_ascii_digit() => self.number(d)?,
            a if a.is_alphabetic() || a == '_' => self.identifier(a),

            other => return Err(self.error(format!("Unexpected character '{}'", other))),
        };
        Ok(self.token(kind))
    }

    pub fn tokenize(mut self) -> Result<Vec<Token>, Diagnostic> {
        let mut tokens = Vec::new();
        loop {
            let token = self.next_token()?;
            let done = token.kind == TokenKind::Eof;
            tokens.push(token);
            if done {
                return Ok(tokens);
            }
        }
    }
}

fn keyword(text: &str) -> Option<TokenKind> {
    Some(match text {
        "fn" => TokenKind::Fn,
        "if" => TokenKind::If,
        "elif" => TokenKind::Elif,
        "else" => TokenKind::Else,
        "while" => TokenKind::While,
        "for" => TokenKind::For,
        "return" => TokenKind::Return,
        "priv" => TokenKind::Priv,
        "true" => TokenKind::True,
        "false" => TokenKind::False,
        "and" => TokenKind::And,
        "or" => TokenKind::Or,
        "not" => TokenKind::Not,
        "import" => TokenKind::Import,
        "as" => TokenKind::As,
        "break" => TokenKind::Break,
        "continue" => TokenKind::Continue,
        "pass" => TokenKind::Pass,
        "in" => TokenKind::In,
        "try" => TokenKind::Try,
        "catch" => TokenKind::Catch,
        "throw" => TokenKind::Throw,
        "match" => TokenKind::Match,
        _ => return None,
    })
}
