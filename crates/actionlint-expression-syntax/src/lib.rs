//! Expression syntax ported from actionlint's `expr_lexer.go` and `expr_parser.go`.
//!
//! Semantic coverage is intentionally limited to context/function names and arity.
//! A successful check does not establish type or workflow-context correctness.

/// Checks provided by this module; callers should include these in coverage reports.
pub const COVERAGE: &[&str] = &[
    "expression lexing and precedence parsing",
    "single quoted strings with doubled quote escapes and embedded delimiters",
    "UTF-8 byte offsets",
    "global context names",
    "builtin function names and argument counts",
    "case() argument parity",
];

/// Semantic checks which this bounded prototype does not implement.
pub const UNSUPPORTED: &[&str] = &[
    "expression type inference and operand or argument type validation",
    "object property schemas and dynamic matrix, needs, steps, inputs or jobs contexts",
    "context and special function availability at individual workflow keys",
    "format() placeholder validation and fromJSON() JSON validation",
    "configuration variable and secret declarations",
    "untrusted input and constant expression checks",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprDiagnostic {
    /// Zero-based UTF-8 byte offset from the expression body, after `${{`.
    pub offset: usize,
    pub message: String,
}

/// Finds the first `}}` outside a single quoted string, returning its end offset.
/// `source` starts immediately after `${{`; an unterminated expression returns None.
pub fn expression_end(source: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut quoted = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if quoted && bytes.get(i + 1) == Some(&b'\'') => i += 2,
            b'\'' => {
                quoted = !quoted;
                i += 1;
            }
            b'}' if !quoted && bytes.get(i + 1) == Some(&b'}') => return Some(i + 2),
            _ => i += 1,
        }
    }
    None
}

const PUNCT: &str =
    "''', '}', '(', ')', '[', ']', '.', '!', '<', '>', '=', '&', '|', '*', ',', ' '";
const DIGITS: &str = "'0'..'9'";
const MAX_DEPTH: usize = 128;
const CONTEXTS: &[&str] = &[
    "env", "github", "inputs", "job", "matrix", "needs", "runner", "secrets", "steps", "strategy",
    "vars",
];
const FUNCTIONS: &[&str] = &[
    "always",
    "cancelled",
    "case",
    "contains",
    "endswith",
    "failure",
    "format",
    "fromjson",
    "hashfiles",
    "join",
    "startswith",
    "success",
    "tojson",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    End,
    Ident,
    String,
    Int,
    Float,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Dot,
    Not,
    Less,
    LessEq,
    Greater,
    GreaterEq,
    Eq,
    NotEq,
    And,
    Or,
    Star,
    Comma,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::End => "END",
            Self::Ident => "IDENT",
            Self::String => "STRING",
            Self::Int => "INTEGER",
            Self::Float => "FLOAT",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::Dot => ".",
            Self::Not => "!",
            Self::Less => "<",
            Self::LessEq => "<=",
            Self::Greater => ">",
            Self::GreaterEq => ">=",
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::And => "&&",
            Self::Or => "||",
            Self::Star => "*",
            Self::Comma => ",",
        }
    }

    fn precedence(self) -> u8 {
        match self {
            Self::Or => 1,
            Self::And => 2,
            Self::Less
            | Self::LessEq
            | Self::Greater
            | Self::GreaterEq
            | Self::Eq
            | Self::NotEq => 3,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
    offset: usize,
}

struct Lexer<'a> {
    source: &'a str,
    position: usize,
    error: Option<ExprDiagnostic>,
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            c if c.is_control() && (c as u32) < 0x80 => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c if c.is_control()
                || (c.is_whitespace() && c != ' ')
                || c.escape_debug().to_string().starts_with("\\u{") =>
            {
                if (c as u32) <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", c as u32));
                } else {
                    out.push_str(&format!("\\U{:08x}", c as u32));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn quotes(items: &[&str]) -> String {
    items
        .iter()
        .map(|s| quote(s))
        .collect::<Vec<_>>()
        .join(", ")
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<u8> {
        self.source.as_bytes().get(self.position).copied()
    }

    fn token(&self, start: usize, kind: Kind) -> Token<'a> {
        Token {
            kind,
            text: &self.source[start..self.position],
            offset: start,
        }
    }

    fn fail(&mut self, message: String) -> Token<'a> {
        if self.error.is_none() {
            self.error = Some(ExprDiagnostic {
                offset: self.position,
                message,
            });
        }
        self.token(self.position, Kind::End)
    }

    fn unexpected(&mut self, where_: &str, expected: &str) -> Token<'a> {
        let ch = self.source[self.position..].chars().next();
        if ch == Some('\0') {
            return self.fail("scan error while lexing expression: invalid character NUL".into());
        }
        let what = match ch {
            None => "EOF".to_owned(),
            Some('\'') => "character '\\''".to_owned(),
            Some('"') => "character '\"'".to_owned(),
            Some(c) => {
                let s = quote(&c.to_string());
                format!("character '{}'", &s[1..s.len() - 1])
            }
        };
        let note = if ch == Some('"') {
            ". do you mean string literals? only single quotes are available for string delimiter"
        } else {
            ""
        };
        self.fail(format!(
            "got unexpected {what} while lexing {where_}, expecting {expected}{note}"
        ))
    }

    fn number(&mut self, start: usize) -> Token<'a> {
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        if self.peek() == Some(b'0') {
            self.position += 1;
            if self.peek() == Some(b'x') {
                self.position += 1;
                if self.peek() == Some(b'0') {
                    self.position += 1;
                } else {
                    if !self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                        return self.unexpected("hex integer", "'0'..'9', 'a'..'f', 'A'..'F'");
                    }
                    while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                        self.position += 1;
                    }
                }
                if self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
                    return self.unexpected(
                        &format!(
                            "character following hex integer {}",
                            &self.source[start..self.position]
                        ),
                        PUNCT,
                    );
                }
                return self.token(start, Kind::Int);
            }
        } else {
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return self.unexpected("integer part of number", DIGITS);
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.position += 1;
            }
        }
        let mut kind = Kind::Int;
        if self.peek() == Some(b'.') {
            self.position += 1;
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return self.unexpected("fraction part of float number", DIGITS);
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.position += 1;
            }
            kind = Kind::Float;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.position += 1;
            }
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return self.unexpected("exponent part of float number", DIGITS);
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.position += 1;
            }
            kind = Kind::Float;
        }
        if self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
            return self.unexpected(
                &format!(
                    "character following number {}",
                    &self.source[start..self.position]
                ),
                PUNCT,
            );
        }
        self.token(start, kind)
    }

    fn next(&mut self) -> Token<'a> {
        while matches!(self.peek(), Some(b' ' | b'\r' | b'\n' | b'\t')) {
            self.position += 1;
        }
        let start = self.position;
        let Some(ch) = self.peek() else {
            return self.fail("unexpected EOF while lexing expression".into());
        };
        if ch.is_ascii_alphabetic() || ch == b'_' {
            self.position += 1;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            {
                self.position += 1;
            }
            return self.token(start, Kind::Ident);
        }
        if ch.is_ascii_digit() || ch == b'-' {
            return self.number(start);
        }
        if ch == b'\'' {
            self.position += 1;
            loop {
                match self.peek() {
                    None => return self.unexpected("end of string literal", "'''"),
                    Some(0) => {
                        return self.fail(
                            "scan error while lexing expression: invalid character NUL".into(),
                        );
                    }
                    Some(b'\'') => {
                        self.position += 1;
                        if self.peek() != Some(b'\'') {
                            return self.token(start, Kind::String);
                        }
                        self.position += 1;
                    }
                    _ => {
                        // Keep every position at a UTF-8 boundary, including error locations.
                        self.position += self.source[self.position..]
                            .chars()
                            .next()
                            .unwrap()
                            .len_utf8();
                    }
                }
            }
        }
        let kind = match ch {
            b'(' => Kind::LParen,
            b')' => Kind::RParen,
            b'[' => Kind::LBracket,
            b']' => Kind::RBracket,
            b'.' => Kind::Dot,
            b'*' => Kind::Star,
            b',' => Kind::Comma,
            b'!' | b'<' | b'>' => {
                self.position += 1;
                let eq = self.peek() == Some(b'=');
                if eq {
                    self.position += 1;
                }
                return self.token(
                    start,
                    match (ch, eq) {
                        (b'!', false) => Kind::Not,
                        (b'!', true) => Kind::NotEq,
                        (b'<', false) => Kind::Less,
                        (b'<', true) => Kind::LessEq,
                        (b'>', false) => Kind::Greater,
                        _ => Kind::GreaterEq,
                    },
                );
            }
            b'}' | b'=' | b'&' | b'|' => {
                self.position += 1;
                let (where_, expected, kind) = match ch {
                    b'}' => ("end marker }}", "'}'", Kind::End),
                    b'=' => ("== operator", "'='", Kind::Eq),
                    b'&' => ("&& operator", "'&'", Kind::And),
                    _ => ("|| operator", "'|'", Kind::Or),
                };
                if self.peek() != Some(ch) {
                    return self.unexpected(where_, expected);
                }
                self.position += 1;
                return self.token(start, kind);
            }
            0 => {
                return self
                    .fail("scan error while lexing expression: invalid character NUL".into());
            }
            _ => {
                return self.unexpected(
                    "expression",
                    &format!("'a'..'z', 'A'..'Z', '_', {DIGITS}, {PUNCT}"),
                );
            }
        };
        self.position += 1;
        self.token(start, kind)
    }
}

type NodeId = usize;

// Arena storage keeps long postfix chains safe to visit and drop without recursion.
enum NodeKind<'a> {
    Literal,
    Variable(&'a str),
    Call(&'a str, Vec<NodeId>),
    Unary(NodeId),
    Binary(NodeId, NodeId),
}

struct Node<'a> {
    offset: usize,
    kind: NodeKind<'a>,
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    current: Token<'a>,
    nodes: Vec<Node<'a>>,
    error: Option<ExprDiagnostic>,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        let mut lexer = Lexer {
            source,
            position: 0,
            error: None,
        };
        let current = lexer.next();
        Self {
            lexer,
            current,
            nodes: Vec::new(),
            error: None,
        }
    }

    fn next(&mut self) -> Token<'a> {
        let old = self.current;
        self.current = self.lexer.next();
        old
    }

    fn add(&mut self, offset: usize, kind: NodeKind<'a>) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { offset, kind });
        id
    }

    fn fail(&mut self, message: String) -> Option<NodeId> {
        if self.error.is_none() {
            self.error = Some(ExprDiagnostic {
                offset: self.current.offset,
                message,
            });
        }
        None
    }

    fn unexpected(&mut self, where_: &str, expected: &[Kind]) -> Option<NodeId> {
        let what = if self.current.kind == Kind::End {
            "end of input".to_owned()
        } else {
            format!("token {}", quote(self.current.kind.name()))
        };
        self.fail(format!(
            "unexpected {what} while parsing {where_}. expecting {}",
            quotes(&expected.iter().map(|k| k.name()).collect::<Vec<_>>())
        ))
    }

    fn guard(&mut self, depth: usize) -> bool {
        if depth < MAX_DEPTH {
            return true;
        }
        self.fail(format!(
            "expression nesting exceeds prototype limit of {MAX_DEPTH}"
        ));
        false
    }

    fn expression(&mut self, min: u8, depth: usize) -> Option<NodeId> {
        if !self.guard(depth) {
            return None;
        }
        let mut left = self.prefix(depth + 1)?;
        loop {
            let precedence = self.current.kind.precedence();
            if precedence < min || precedence == 0 {
                return Some(left);
            }
            self.next();
            // The Go parser makes each binary precedence tier right associative.
            let right = self.expression(precedence, depth + 1)?;
            left = self.add(self.nodes[left].offset, NodeKind::Binary(left, right));
        }
    }

    fn prefix(&mut self, depth: usize) -> Option<NodeId> {
        if !self.guard(depth) {
            return None;
        }
        if self.current.kind == Kind::Not {
            let token = self.next();
            let operand = self.prefix(depth + 1)?;
            return Some(self.add(token.offset, NodeKind::Unary(operand)));
        }
        let mut base = self.primary(depth + 1)?;
        loop {
            match self.current.kind {
                Kind::Dot => {
                    self.next();
                    if !matches!(self.current.kind, Kind::Ident | Kind::Star) {
                        return self.unexpected("object property dereference like 'a.b' or array element dereference like 'a.*'", &[Kind::Ident, Kind::Star]);
                    }
                    self.next();
                    base = self.add(self.nodes[base].offset, NodeKind::Unary(base));
                }
                Kind::LBracket => {
                    self.next();
                    let index = self.expression(1, depth + 1)?;
                    if self.current.kind != Kind::RBracket {
                        return self
                            .unexpected("closing bracket ']' for index access", &[Kind::RBracket]);
                    }
                    self.next();
                    base = self.add(self.nodes[base].offset, NodeKind::Binary(base, index));
                }
                _ => return Some(base),
            }
        }
    }

    fn primary(&mut self, depth: usize) -> Option<NodeId> {
        if !self.guard(depth) {
            return None;
        }
        let token = self.current;
        match token.kind {
            Kind::Ident => {
                self.next();
                if self.current.kind == Kind::LParen {
                    self.next();
                    let mut args = Vec::new();
                    if self.current.kind != Kind::RParen {
                        loop {
                            args.push(self.expression(1, depth + 1)?);
                            match self.current.kind {
                                Kind::Comma => {
                                    self.next();
                                }
                                Kind::RParen => break,
                                _ => {
                                    return self.unexpected(
                                        "arguments of function call",
                                        &[Kind::Comma, Kind::RParen],
                                    );
                                }
                            }
                        }
                    }
                    self.next();
                    Some(self.add(token.offset, NodeKind::Call(token.text, args)))
                } else {
                    Some(self.add(
                        token.offset,
                        if matches!(token.text, "true" | "false" | "null") {
                            NodeKind::Literal
                        } else {
                            NodeKind::Variable(token.text)
                        },
                    ))
                }
            }
            Kind::LParen => {
                self.next();
                let nested = self.expression(1, depth + 1)?;
                if self.current.kind != Kind::RParen {
                    return self
                        .unexpected("closing ')' of nested expression (...)", &[Kind::RParen]);
                }
                self.next();
                Some(nested)
            }
            Kind::Int | Kind::Float => {
                let is_int = token.kind == Kind::Int;
                let invalid = if is_int {
                    let (negative, digits) = token
                        .text
                        .strip_prefix('-')
                        .map_or((false, token.text), |s| (true, s));
                    let (radix, digits) =
                        digits.strip_prefix("0x").map_or((10, digits), |s| (16, s));
                    let value = i64::from_str_radix(digits, radix)
                        .ok()
                        .and_then(|i| if negative { i.checked_neg() } else { Some(i) });
                    value.is_none_or(|i| i < i32::MIN as i64 || i > i32::MAX as i64)
                } else {
                    token.text.parse::<f64>().map_or(true, |f| !f.is_finite())
                };
                if invalid {
                    let (label, function) = if is_int {
                        ("integer", "ParseInt")
                    } else {
                        ("float", "ParseFloat")
                    };
                    return self.fail(format!("parsing invalid {label} literal {}: strconv.{function}: parsing {}: value out of range", quote(token.text), quote(token.text)));
                }
                self.next();
                Some(self.add(token.offset, NodeKind::Literal))
            }
            Kind::String => {
                self.next();
                Some(self.add(token.offset, NodeKind::Literal))
            }
            _ => self.unexpected(
                "variable access, function call, null, bool, int, float or string",
                &[
                    Kind::Ident,
                    Kind::LParen,
                    Kind::Int,
                    Kind::Float,
                    Kind::String,
                ],
            ),
        }
    }

    fn parse(&mut self) -> Result<NodeId, ExprDiagnostic> {
        let root = self.expression(1, 0);
        if let Some(error) = self.lexer.error.take().or_else(|| self.error.take()) {
            return Err(error);
        }
        if self.current.kind != Kind::End {
            let offset = self.current.offset;
            let mut remaining = vec![self.current.kind.name()];
            loop {
                let token = self.lexer.next();
                if token.kind == Kind::End {
                    break;
                }
                remaining.push(token.kind.name());
            }
            return Err(ExprDiagnostic {
                offset,
                message: format!(
                    "parser did not reach end of input after parsing the expression. {} remaining token(s) in the input: {}",
                    remaining.len(),
                    quotes(&remaining)
                ),
            });
        }
        // Every failed production sets an error. Avoid panics even if that invariant changes.
        root.ok_or_else(|| ExprDiagnostic {
            offset: self.current.offset,
            message: "expression parser could not produce an expression".into(),
        })
    }
}

struct Signature {
    text: &'static str,
    count: usize,
    variadic: bool,
}

fn signatures(name: &str) -> Vec<Signature> {
    let fixed = |text, count| Signature {
        text,
        count,
        variadic: false,
    };
    let variadic = |text, count| Signature {
        text,
        count,
        variadic: true,
    };
    match name {
        "contains" => vec![
            fixed("contains(string, string) -> bool", 2),
            fixed("contains(array<any>, any) -> bool", 2),
        ],
        "startswith" => vec![fixed("startsWith(string, string) -> bool", 2)],
        "endswith" => vec![fixed("endsWith(string, string) -> bool", 2)],
        "format" => vec![variadic("format(string, any...) -> string", 2)],
        "join" => vec![
            fixed("join(array<string>, string) -> string", 2),
            fixed("join(array<string>) -> string", 1),
        ],
        "tojson" => vec![fixed("toJSON(any) -> string", 1)],
        "fromjson" => vec![fixed("fromJSON(string) -> any", 1)],
        "hashfiles" => vec![variadic("hashFiles(string...) -> string", 1)],
        "success" => vec![fixed("success() -> bool", 0)],
        "always" => vec![fixed("always() -> bool", 0)],
        "cancelled" => vec![fixed("cancelled() -> bool", 0)],
        "failure" => vec![fixed("failure() -> bool", 0)],
        "case" => vec![variadic("case(bool, any, any...) -> any", 3)],
        _ => vec![],
    }
}

fn check_semantics(nodes: &[Node<'_>], root: NodeId) -> Vec<ExprDiagnostic> {
    let mut diagnostics = Vec::new();
    let mut visit = vec![(root, false)];
    while let Some((id, after_children)) = visit.pop() {
        let node = &nodes[id];
        let mut error = |message| {
            diagnostics.push(ExprDiagnostic {
                offset: node.offset,
                message,
            })
        };
        match &node.kind {
            NodeKind::Literal => {}
            NodeKind::Variable(name) => {
                if !CONTEXTS.contains(&name.to_ascii_lowercase().as_str()) {
                    error(format!(
                        "undefined variable {}. available variables are {}",
                        quote(name),
                        quotes(CONTEXTS)
                    ));
                }
            }
            NodeKind::Call(name, args) => {
                let lower = name.to_ascii_lowercase();
                if !FUNCTIONS.contains(&lower.as_str()) {
                    error(format!(
                        "undefined function {}. available functions are {}",
                        quote(name),
                        quotes(FUNCTIONS)
                    ));
                    // Like Go, an unknown callee suppresses argument semantic checks.
                } else if !after_children {
                    visit.push((id, true));
                    visit.extend(args.iter().rev().map(|arg| (*arg, false)));
                } else {
                    let signatures = signatures(&lower);
                    if !signatures.iter().any(|sig| {
                        if sig.variadic {
                            args.len() >= sig.count
                        } else {
                            args.len() == sig.count
                        }
                    }) {
                        for sig in signatures {
                            error(format!(
                                "number of arguments is wrong. function {} takes {}{} parameters but {} arguments are given",
                                quote(sig.text),
                                if sig.variadic { "at least " } else { "" },
                                sig.count,
                                args.len()
                            ));
                        }
                    } else if lower == "case" && args.len() % 2 == 0 {
                        error(format!(
                            "case() requires an odd number of arguments (pred/value pairs + default) but got {}",
                            args.len()
                        ));
                    }
                }
            }
            NodeKind::Unary(operand) => visit.push((*operand, false)),
            NodeKind::Binary(left, right) => {
                visit.push((*right, false));
                visit.push((*left, false));
            }
        }
    }
    diagnostics
}

/// Parses an expression body terminated by `}}`, then performs bounded semantic checks.
/// Text following the first complete expression is ignored, matching the Go parser.
pub fn check_expression(source: &str) -> Vec<ExprDiagnostic> {
    let mut parser = Parser::new(source);
    match parser.parse() {
        Ok(root) => check_semantics(&parser.nodes, root),
        Err(error) => vec![error],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_representative_syntax() {
        for source in [
            " github.event.pull_request.labels.*.name }}",
            " !success() || contains(github.event.labels.*.name, 'ready') && 1 < 2 }}",
            " fromJSON('[1,2]')[0] == -0x1f }}",
            " format('a''b {0}', (env.NAME || github.ref)) }}",
            " null == false || -1.2e+3 < 0.01 }}",
            " GITHUB.EVENT[env.KEY].name }}",
            " case(true, 'a', false, 'b', 'default') }}",
        ] {
            assert_eq!(check_expression(source), [], "{source}");
        }
    }

    #[test]
    fn quoted_delimiters_are_part_of_the_string() {
        for source in [
            " '}}' }} trailing",
            " 'a''}}b' }} trailing",
            " contains('x}}y', '}}') }} trailing",
        ] {
            let end = expression_end(source).unwrap();
            assert_eq!(&source[end..], " trailing");
            assert_eq!(check_expression(source), []);
        }
        assert_eq!(expression_end(" 'unterminated }}"), None);
        assert_eq!(expression_end(" github.ref "), None);
        assert_eq!(expression_end(" 'é🙂}}' }}"), Some(" 'é🙂}}' }}".len()));
    }

    #[test]
    fn unknown_names_and_keyword_case_are_checked() {
        let errors = check_expression(" GITHUB.ref && TRUE || nonexistent }}");
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].offset, 15);
        assert!(
            errors[0]
                .message
                .starts_with("undefined variable \"TRUE\".")
        );
        assert!(
            errors[1]
                .message
                .starts_with("undefined variable \"nonexistent\".")
        );
        let errors = check_expression(" unknown(also_unknown) }}");
        assert_eq!(errors.len(), 1);
        assert!(
            errors[0]
                .message
                .starts_with("undefined function \"unknown\".")
        );
    }

    #[test]
    fn argument_count_errors_include_every_overload() {
        assert_eq!(check_expression(" contains() }}").len(), 2);
        let errors = check_expression(" format('no placeholders') }}");
        assert_eq!(
            errors[0].message,
            "number of arguments is wrong. function \"format(string, any...) -> string\" takes at least 2 parameters but 1 arguments are given"
        );
        assert_eq!(check_expression(" join(fromJSON('[]')) }}"), []);
        assert_eq!(check_expression(" SUCCESS() }}"), []);
        assert!(
            check_expression(" hashFiles() }}")[0]
                .message
                .contains("at least 1")
        );
        assert!(
            check_expression(" case(true, 1, false, 2) }}")[0]
                .message
                .contains("odd number")
        );
    }

    #[test]
    fn syntax_errors_preserve_reference_messages() {
        let cases = [
            (
                " }}",
                "unexpected end of input while parsing variable access, function call, null, bool, int, float or string. expecting \"IDENT\", \"(\", \"INTEGER\", \"FLOAT\", \"STRING\"",
            ),
            (
                " github. }}",
                "unexpected end of input while parsing object property dereference like 'a.b' or array element dereference like 'a.*'. expecting \"IDENT\", \"*\"",
            ),
            (
                " github[0) }}",
                "unexpected token \")\" while parsing closing bracket ']' for index access. expecting \"]\"",
            ),
            (
                " (true] }}",
                "unexpected token \"]\" while parsing closing ')' of nested expression (...). expecting \")\"",
            ),
            (
                " join('a' 'b') }}",
                "unexpected token \"STRING\" while parsing arguments of function call. expecting \",\", \")\"",
            ),
            (
                " true other inputs }}",
                "parser did not reach end of input after parsing the expression. 2 remaining token(s) in the input: \"IDENT\", \"IDENT\"",
            ),
        ];
        for (source, message) in cases {
            assert_eq!(check_expression(source)[0].message, message, "{source}");
        }
    }

    #[test]
    fn malformed_numbers_and_missing_end_markers() {
        for (source, message) in [
            (" 01 }}", "character following number 0"),
            (" 0x01 }}", "character following hex integer 0x0"),
            (" -word }}", "integer part of number"),
            (" 1. }}", "fraction part of float number"),
            (" 1e+ }}", "exponent part of float number"),
            (" 2147483648 }}", "value out of range"),
            (" 1e999 }}", "value out of range"),
            (" 'abc }}", "end of string literal"),
            (" github.ref", "unexpected EOF while lexing expression"),
            (" true }x", "end marker }}"),
            (" \"string\" }}", "only single quotes are available"),
        ] {
            assert!(
                check_expression(source)[0].message.contains(message),
                "{source}"
            );
        }
    }

    #[test]
    fn unicode_offsets_count_bytes_not_characters() {
        let source = " 'é🙂' == unknown }}";
        assert_eq!(
            check_expression(source)[0].offset,
            source.find("unknown").unwrap()
        );
        let source = " 'é🙂' && λ }}";
        let error = &check_expression(source)[0];
        assert_eq!(error.offset, source.find('λ').unwrap());
        assert!(error.message.contains("character 'λ'"));
    }

    #[test]
    fn invisible_unicode_and_nul_match_reference_diagnostics() {
        for (ch, escaped) in [
            ('\u{00a0}', "\\u00a0"),
            ('\u{200b}', "\\u200b"),
            ('\u{feff}', "\\ufeff"),
            ('\u{0085}', "\\u0085"),
        ] {
            let source = format!(" true && {ch} }}}}");
            let error = &check_expression(&source)[0];
            assert_eq!(error.offset, 9);
            assert!(error.message.contains(&format!("character '{escaped}'")));
        }
        for source in [" 'a\0b' }}", " true && \0 }}", " 1e\0 }}"] {
            let error = &check_expression(source)[0];
            assert_eq!(error.offset, source.find('\0').unwrap());
            assert_eq!(
                error.message,
                "scan error while lexing expression: invalid character NUL"
            );
        }
    }

    #[test]
    fn nesting_limit_and_long_postfix_chains_do_not_panic() {
        let deep = format!("{}true{} }}}}", "(".repeat(1000), ")".repeat(1000));
        assert!(
            check_expression(&deep)[0]
                .message
                .contains("nesting exceeds")
        );
        let unary = format!("{}true }}}}", "!".repeat(1000));
        assert!(
            check_expression(&unary)[0]
                .message
                .contains("nesting exceeds")
        );
        let postfix = format!("github{} }}}}", ".event".repeat(20_000));
        assert_eq!(check_expression(&postfix), []);
    }

    #[test]
    fn comparison_precedence_matches_reference_tree() {
        let mut parser = Parser::new("true == false != null && true || false }}");
        let root = parser.parse().unwrap();
        let NodeKind::Binary(and, _) = parser.nodes[root].kind else {
            panic!("expected OR")
        };
        let NodeKind::Binary(comparison, _) = parser.nodes[and].kind else {
            panic!("expected AND")
        };
        let NodeKind::Binary(_, rhs) = parser.nodes[comparison].kind else {
            panic!("expected comparison")
        };
        assert!(
            matches!(parser.nodes[rhs].kind, NodeKind::Binary(_, _)),
            "comparisons associate to the right"
        );
    }
}
