//! Statement parser. An incomplete stream keeps only its last statement pending.
use std::{collections::BTreeMap, sync::Arc};

use serde_json::Value;

use crate::{Error, Result, functions::number};

pub(crate) const MAX_BYTES: usize = 512 * 1024;
const MAX_TOKENS: usize = 100_000;
const MAX_DEPTH: usize = 64;

/// Match only explicit OpenUI blocks. Leave the host's other fenced languages alone.
pub fn is_openui_fence(info: &str) -> bool {
    matches!(info.trim(), "openui" | "openui-lang" | "oui")
}

pub(crate) type Expr = Arc<Expression>;

#[derive(Debug)]
pub(crate) enum Expression {
    Data(Value),
    State(String),
    Ref(String),
    List(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Call(String, Vec<Expr>),
    Access(Expr, Expr, bool),
    Unary(Op, Expr),
    Binary(Op, Expr, Expr),
    If(Expr, Expr, Expr),
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub(crate) enum Op {
    Or,
    And,
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Not,
}

impl Op {
    fn priority(self) -> u8 {
        match self {
            Self::Or => 1,
            Self::And => 2,
            Self::Eq | Self::Ne => 3,
            Self::Gt | Self::Ge | Self::Lt | Self::Le => 4,
            Self::Add | Self::Sub => 5,
            Self::Mul | Self::Div | Self::Rem => 6,
            Self::Not => 7,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Name(String),
    Literal(Value),
    Op(Op),
    Symbol(char),
    End,
}

struct Parser<'a> {
    rest: &'a str,
    line: usize,
    column: usize,
    offset: usize,
    next: Token,
    remaining: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, message: impl Into<String>) -> Error {
        Error::Syntax {
            line: self.line,
            column: self.column,
            message: message.into(),
        }
    }

    fn lex(&mut self) -> Result<Token> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(Error::Limit("tokens"))?;
        let s = self.rest.trim_start();
        self.offset += self.rest.len() - s.len();
        self.column = self.offset + 1;
        let Some(&b) = s.as_bytes().first() else {
            return Ok(Token::End);
        };
        let bytes = s.as_bytes();
        let mut len = 1;
        let token = match b {
            b'"' => {
                let mut escaped = false;
                loop {
                    let ch = bytes
                        .get(len)
                        .ok_or_else(|| self.error("unterminated string"))?;
                    len += 1;
                    if !escaped && *ch == b'"' {
                        break;
                    }
                    escaped = !escaped && *ch == b'\\';
                }
                Token::Literal(
                    serde_json::from_str(&s[..len])
                        .map_err(|_| self.error("invalid string escape"))?,
                )
            }
            b'0'..=b'9' | b'.' if b != b'.' || bytes.get(1).is_some_and(u8::is_ascii_digit) => {
                while bytes.get(len).is_some_and(u8::is_ascii_digit) {
                    len += 1;
                }
                if b != b'.' && bytes.get(len) == Some(&b'.') {
                    len += 1;
                    while bytes.get(len).is_some_and(u8::is_ascii_digit) {
                        len += 1;
                    }
                }
                if matches!(bytes.get(len), Some(b'e' | b'E')) {
                    len += 1;
                    if matches!(bytes.get(len), Some(b'-' | b'+')) {
                        len += 1;
                    }
                    while bytes.get(len).is_some_and(u8::is_ascii_digit) {
                        len += 1;
                    }
                }
                let v = s[..len]
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| self.error("invalid number"))?;
                Token::Literal(number(v))
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' | b'@' => {
                if matches!(b, b'$' | b'@')
                    && !bytes
                        .get(1)
                        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                {
                    return Err(self.error("expected a name after prefix"));
                }
                while bytes
                    .get(len)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    len += 1;
                }
                match &s[..len] {
                    "true" => Token::Literal(Value::Bool(true)),
                    "false" => Token::Literal(Value::Bool(false)),
                    "null" => Token::Literal(Value::Null),
                    name => Token::Name(name.to_owned()),
                }
            }
            b'/' if s.starts_with("//") => return Ok(Token::End),
            _ => {
                let pair = match s.get(..2) {
                    Some("==") => Some(Op::Eq),
                    Some("!=") => Some(Op::Ne),
                    Some(">=") => Some(Op::Ge),
                    Some("<=") => Some(Op::Le),
                    Some("&&") => Some(Op::And),
                    Some("||") => Some(Op::Or),
                    _ => None,
                };
                if let Some(op) = pair {
                    len = 2;
                    Token::Op(op)
                } else {
                    match b {
                        b'>' => Token::Op(Op::Gt),
                        b'<' => Token::Op(Op::Lt),
                        b'+' => Token::Op(Op::Add),
                        b'-' => Token::Op(Op::Sub),
                        b'*' => Token::Op(Op::Mul),
                        b'/' => Token::Op(Op::Div),
                        b'%' => Token::Op(Op::Rem),
                        b'!' => Token::Op(Op::Not),
                        b'=' | b'?' | b':' | b'.' | b'(' | b')' | b'[' | b']' | b'{' | b'}'
                        | b',' | b';' => Token::Symbol(b as char),
                        _ => return Err(self.error("unexpected character")),
                    }
                }
            }
        };
        self.rest = &s[len..];
        self.offset += len;
        Ok(token)
    }

    fn take(&mut self) -> Result<Token> {
        let next = self.lex()?;
        Ok(std::mem::replace(&mut self.next, next))
    }

    fn eat(&mut self, symbol: char) -> Result<bool> {
        if self.next == Token::Symbol(symbol) {
            self.take()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect(&mut self, symbol: char) -> Result<()> {
        if self.eat(symbol)? {
            Ok(())
        } else {
            Err(self.error(format!("expected '{symbol}'")))
        }
    }

    fn args(&mut self, end: char, depth: usize) -> Result<Vec<Expr>> {
        let mut args = Vec::new();
        while !self.eat(end)? {
            args.push(self.expr(0, depth)?);
            if self.eat(end)? {
                break;
            }
            self.expect(',')?;
        }
        Ok(args)
    }

    fn expr(&mut self, min: u8, mut depth: usize) -> Result<Expr> {
        use Expression as E;
        if depth >= MAX_DEPTH {
            return Err(Error::Limit("expression depth"));
        }
        depth += 1;
        let mut left = match self.take()? {
            Token::Literal(v) => Arc::new(E::Data(v)),
            Token::Name(name) if name.starts_with('$') => Arc::new(E::State(name[1..].into())),
            Token::Name(name) if self.eat('(')? => Arc::new(E::Call(name, self.args(')', depth)?)),
            Token::Name(name) if !name.starts_with('@') => Arc::new(E::Ref(name)),
            Token::Symbol('(') => {
                let value = self.expr(0, depth)?;
                self.expect(')')?;
                value
            }
            Token::Symbol('[') => Arc::new(E::List(self.args(']', depth)?)),
            Token::Symbol('{') => {
                let mut entries = Vec::new();
                while !self.eat('}')? {
                    let key = match self.take()? {
                        Token::Name(k) | Token::Literal(Value::String(k)) => k,
                        _ => return Err(self.error("expected object key")),
                    };
                    self.expect(':')?;
                    entries.push((key, self.expr(0, depth)?));
                    if self.eat('}')? {
                        break;
                    }
                    self.expect(',')?;
                }
                Arc::new(E::Object(entries))
            }
            Token::Op(op @ (Op::Not | Op::Sub | Op::Add)) => {
                Arc::new(E::Unary(op, self.expr(7, depth)?))
            }
            _ => return Err(self.error("expected expression")),
        };
        loop {
            if depth > MAX_DEPTH {
                return Err(Error::Limit("expression depth"));
            }
            if self.eat('.')? {
                let Token::Name(key) = self.take()? else {
                    return Err(self.error("expected member name"));
                };
                left = Arc::new(E::Access(left, Arc::new(E::Data(Value::String(key))), true));
            } else if self.eat('[')? {
                let key = self.expr(0, depth)?;
                self.expect(']')?;
                left = Arc::new(E::Access(left, key, false));
            } else if let Token::Op(op) = self.next
                && op.priority() >= min
                && op != Op::Not
            {
                self.take()?;
                left = Arc::new(E::Binary(op, left, self.expr(op.priority() + 1, depth)?));
            } else if min == 0 && self.eat('?')? {
                let yes = self.expr(0, depth)?;
                self.expect(':')?;
                left = Arc::new(E::If(left, yes, self.expr(0, depth)?));
            } else {
                break;
            }
            depth += 1;
        }
        Ok(left)
    }
}

/// Immutable compiled declarations. Cloning a program shares all expression trees.
#[derive(Default, Clone, Debug)]
pub struct Program {
    pub(crate) definitions: BTreeMap<String, Expr>,
    pub(crate) defaults: BTreeMap<String, Expr>,
    pub(crate) partial: bool,
}

impl Program {
    /// Parse a complete OpenUI Lang response, optionally in an OpenUI code fence.
    pub fn parse(source: &str) -> Result<Self> {
        let mut stream = Stream::default();
        stream.push(source)?;
        stream.finish()
    }

    pub fn has_root(&self) -> bool {
        self.definitions.contains_key("root")
    }
}

impl std::str::FromStr for Program {
    type Err = Error;
    fn from_str(source: &str) -> Result<Self> {
        Self::parse(source)
    }
}

/// Incremental line-oriented decoder. Pass UTF-8 text deltas, not growing snapshots.
/// A partial last line never replaces a valid earlier statement.
#[derive(Debug, Clone)]
pub struct Stream {
    program: Program,
    pending: String,
    line: usize,
    bytes: usize,
    remaining: usize,
    fence: bool,
    closed: bool,
    failed: Option<Error>,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            program: Program {
                partial: true,
                ..Default::default()
            },
            pending: String::new(),
            line: 0,
            bytes: 0,
            remaining: MAX_TOKENS,
            fence: false,
            closed: false,
            failed: None,
        }
    }
}

impl Stream {
    /// Returns true when at least one new statement was completed.
    pub fn push(&mut self, delta: &str) -> Result<bool> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        self.bytes = self.bytes.saturating_add(delta.len());
        if self.bytes > MAX_BYTES {
            self.failed = Some(Error::Limit("source bytes"));
            return Err(Error::Limit("source bytes"));
        }
        let mut changed = false;
        for segment in delta.split_inclusive('\n') {
            self.pending.push_str(segment);
            if segment.ends_with('\n') {
                match self.complete_line() {
                    Ok(updated) => changed |= updated,
                    Err(err) => {
                        self.failed = Some(err.clone());
                        return Err(err);
                    }
                }
            }
        }
        Ok(changed)
    }

    fn complete_line(&mut self) -> Result<bool> {
        self.line += 1;
        let input = std::mem::take(&mut self.pending);
        let line = input.trim();
        if line.is_empty() || line.starts_with("//") {
            return Ok(false);
        }
        let mut parser = Parser {
            rest: &input,
            line: self.line,
            column: 1,
            offset: 0,
            next: Token::End,
            remaining: self.remaining,
        };
        if self.closed {
            return Err(parser.error("unexpected text after closing fence"));
        }
        if let Some(info) = line.strip_prefix("\x60\x60\x60") {
            match info {
                "" if self.fence => self.closed = true,
                s if (s.is_empty() || is_openui_fence(s))
                    && !self.fence
                    && self.remaining == MAX_TOKENS =>
                {
                    self.fence = true
                }
                _ => return Err(parser.error("invalid OpenUI fence")),
            }
            return Ok(false);
        }
        parser.next = parser.lex()?;
        let Token::Name(name) = parser.take()? else {
            return Err(parser.error("expected a declaration"));
        };
        if name.starts_with('@') {
            return Err(parser.error("invalid declaration name"));
        }
        parser.expect('=')?;
        let value = parser.expr(0, 0)?;
        parser.eat(';')?;
        if parser.next != Token::End {
            return Err(parser.error("unexpected text after expression"));
        }
        let (map, key) = match name.strip_prefix('$') {
            Some(key) => (&mut self.program.defaults, key),
            None => (&mut self.program.definitions, name.as_str()),
        };
        if map.contains_key(key) {
            return Err(parser.error(format!("duplicate declaration {name}")));
        }
        map.insert(key.to_owned(), value);
        self.remaining = parser.remaining;
        Ok(true)
    }

    /// A snapshot for progressive display. Missing references become null until defined.
    pub fn preview(&self) -> Option<Program> {
        self.program.has_root().then(|| self.program.clone())
    }

    /// Flush the final line and require a complete root declaration.
    pub fn finish(mut self) -> Result<Program> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        if !self.pending.is_empty() {
            self.complete_line()?;
        }
        if self.fence && !self.closed {
            return Err(Error::Syntax {
                line: self.line,
                column: 1,
                message: "unclosed OpenUI fence".into(),
            });
        }
        if !self.program.has_root() {
            return Err(Error::MissingRoot);
        }
        self.program.partial = false;
        Ok(self.program)
    }
}
