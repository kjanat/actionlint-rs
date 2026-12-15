use std::ops::Range;

use super::posix_shell_variables::read_variables;
use super::source_tokens::template_expression_ranges;
use super::{
    RunnerFile, RunnerFileWriteMode, ScriptReading, UnlistedEnvironmentReadForm, WrittenText,
};
use actionlint_shell_command_analysis::ShellDialect;

pub(crate) fn read(text: &str, dialect: ShellDialect) -> ScriptReading {
    let mut reading = ScriptReading::default();
    read_variables(text, &mut reading);
    let tokens = ShellLexer::new(text).tokens();
    let functions = declared_function_names(&tokens);
    let commands = commands(tokens);
    let mut evaluator = CommandEvaluator {
        text,
        dialect,
        functions,
        reading: &mut reading,
    };
    evaluator.evaluate_list(&commands, &[], Execution::Always);
    reading
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellWord {
    literal: Option<String>,
    range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HereDocumentBody {
    literal: Option<String>,
    range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedirectionOperator {
    Output,
    Append,
    OutputDuplicate,
    BothOutputs,
    BothOutputsAppended,
    Input,
    InputDuplicate,
    HereDocument,
    HereString,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Redirection {
    operator: RedirectionOperator,
    file_descriptor: Option<u32>,
    target: Option<ShellWord>,
    here_document: Option<HereDocumentBody>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListSeparator {
    Newline,
    Semicolon,
    Background,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ShellToken {
    Word(ShellWord),
    Redirection(Redirection),
    Separator(ListSeparator),
    Pipe,
    OpeningParenthesis(usize),
    ClosingParenthesis(usize),
}

struct PendingHereDocument {
    token_index: usize,
    delimiter: String,
    strips_leading_tabs: bool,
    quoted: bool,
}

struct ShellLexer<'text> {
    text: &'text str,
    bytes: &'text [u8],
    templates: Vec<Range<usize>>,
    index: usize,
    tokens: Vec<ShellToken>,
    pending_here_documents: Vec<PendingHereDocument>,
    brace_lookahead: Option<BraceLookahead>,
}

/// The first `}`, white space or `'` after an opening brace, shared by every brace before it.
#[derive(Debug, Clone, Copy)]
struct BraceLookahead {
    boundary: usize,
    closes_with_a_brace: bool,
    last_separator_end: Option<usize>,
}

fn is_operator_byte(byte: u8) -> bool {
    matches!(byte, b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')')
}

impl<'text> ShellLexer<'text> {
    fn new(text: &'text str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            templates: template_expression_ranges(text),
            index: 0,
            tokens: Vec::new(),
            pending_here_documents: Vec::new(),
            brace_lookahead: None,
        }
    }

    fn template_at(&self, index: usize) -> Option<usize> {
        self.templates
            .iter()
            .find(|template| template.start == index)
            .map(|template| template.end)
    }

    fn starts_a_word(&self) -> bool {
        self.index == 0
            || matches!(
                self.bytes[self.index - 1],
                b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'(' | b')'
            )
    }

    fn tokens(mut self) -> Vec<ShellToken> {
        while self.index < self.bytes.len() {
            let byte = self.bytes[self.index];
            let rest = &self.text[self.index..];
            match byte {
                b' ' | b'\t' | b'\r' => self.index += 1,
                b'\\' if self.bytes.get(self.index + 1) == Some(&b'\n') => self.index += 2,
                b'#' if self.starts_a_word() => {
                    self.index += rest.find('\n').unwrap_or(rest.len());
                }
                b'\n' => {
                    self.tokens
                        .push(ShellToken::Separator(ListSeparator::Newline));
                    self.index += 1;
                    self.read_here_document_bodies();
                }
                b';' => {
                    self.tokens
                        .push(ShellToken::Separator(ListSeparator::Semicolon));
                    self.index += if rest.starts_with(";;") { 2 } else { 1 };
                }
                b'&' if rest.starts_with("&&") => {
                    self.tokens.push(ShellToken::Separator(ListSeparator::And));
                    self.index += 2;
                }
                b'&' if rest.starts_with("&>") => {
                    let appended = rest.starts_with("&>>");
                    self.index += if appended { 3 } else { 2 };
                    self.redirection(
                        if appended {
                            RedirectionOperator::BothOutputsAppended
                        } else {
                            RedirectionOperator::BothOutputs
                        },
                        None,
                    );
                }
                b'&' => {
                    self.tokens
                        .push(ShellToken::Separator(ListSeparator::Background));
                    self.index += 1;
                }
                b'|' if rest.starts_with("||") => {
                    self.tokens.push(ShellToken::Separator(ListSeparator::Or));
                    self.index += 2;
                }
                b'|' => {
                    self.tokens.push(ShellToken::Pipe);
                    self.index += if rest.starts_with("|&") { 2 } else { 1 };
                }
                b'(' => {
                    self.tokens.push(ShellToken::OpeningParenthesis(self.index));
                    self.index += 1;
                }
                b')' => {
                    self.tokens.push(ShellToken::ClosingParenthesis(self.index));
                    self.index += 1;
                }
                b'<' | b'>' => self.redirection_operator(None),
                b'0'..=b'9' if self.file_descriptor_before_redirection().is_some() => {
                    let (descriptor, length) =
                        self.file_descriptor_before_redirection().unwrap_or((0, 0));
                    self.index += length;
                    self.redirection_operator(Some(descriptor));
                }
                _ => {
                    let word = self.word();
                    self.tokens.push(ShellToken::Word(word));
                }
            }
        }
        self.tokens
    }

    fn file_descriptor_before_redirection(&self) -> Option<(u32, usize)> {
        if !self.starts_a_word() {
            return None;
        }
        let digits = self.bytes[self.index..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let after = *self.bytes.get(self.index + digits)?;
        if !matches!(after, b'<' | b'>') {
            return None;
        }
        Some((
            self.text[self.index..self.index + digits].parse().ok()?,
            digits,
        ))
    }

    fn redirection_operator(&mut self, file_descriptor: Option<u32>) {
        let rest = &self.text[self.index..];
        let (operator, length) = [
            ("<<<", RedirectionOperator::HereString),
            ("<<-", RedirectionOperator::HereDocument),
            ("<<", RedirectionOperator::HereDocument),
            ("<&", RedirectionOperator::InputDuplicate),
            ("<>", RedirectionOperator::Input),
            ("<", RedirectionOperator::Input),
            (">>", RedirectionOperator::Append),
            (">&", RedirectionOperator::OutputDuplicate),
            (">|", RedirectionOperator::Output),
            (">", RedirectionOperator::Output),
        ]
        .into_iter()
        .find(|(spelling, _)| rest.starts_with(spelling))
        .map_or((RedirectionOperator::Input, 1), |(spelling, operator)| {
            (operator, spelling.len())
        });
        let strips_leading_tabs = rest.starts_with("<<-");
        self.index += length;
        self.redirection(operator, file_descriptor);
        if operator == RedirectionOperator::HereDocument
            && let Some(ShellToken::Redirection(Redirection {
                target: Some(delimiter),
                ..
            })) = self.tokens.last()
        {
            let raw = &self.text[delimiter.range.clone()];
            let quoted = raw.contains(['\'', '"', '\\']);
            let delimiter_text = delimiter.literal.clone().unwrap_or_else(|| raw.to_owned());
            self.pending_here_documents.push(PendingHereDocument {
                token_index: self.tokens.len() - 1,
                delimiter: delimiter_text,
                strips_leading_tabs,
                quoted,
            });
        }
    }

    fn redirection(&mut self, operator: RedirectionOperator, file_descriptor: Option<u32>) {
        while matches!(self.bytes.get(self.index), Some(b' ' | b'\t')) {
            self.index += 1;
        }
        let target = match self.bytes.get(self.index) {
            Some(byte) if !is_operator_byte(*byte) && *byte != b'\n' => Some(self.word()),
            Some(b'-') => Some(self.word()),
            _ => None,
        };
        self.tokens.push(ShellToken::Redirection(Redirection {
            operator,
            file_descriptor,
            target,
            here_document: None,
        }));
    }

    fn read_here_document_bodies(&mut self) {
        for pending in std::mem::take(&mut self.pending_here_documents) {
            let body_start = self.index;
            let mut body = String::new();
            let mut position = self.index;
            let mut body_end = self.bytes.len();
            let mut after = self.bytes.len();
            while position < self.bytes.len() {
                let line_end = self.text[position..]
                    .find('\n')
                    .map_or(self.bytes.len(), |offset| position + offset);
                let mut line = &self.text[position..line_end];
                if pending.strips_leading_tabs {
                    line = line.trim_start_matches('\t');
                }
                if line == pending.delimiter {
                    body_end = position;
                    after = (line_end + 1).min(self.bytes.len());
                    break;
                }
                body.push_str(line);
                body.push('\n');
                position = line_end + 1;
            }
            if position >= self.bytes.len() {
                body_end = self.bytes.len();
                after = self.bytes.len();
            }
            let holds_a_template = self
                .templates
                .iter()
                .any(|template| body_start <= template.start && template.start < body_end);
            let literal = if holds_a_template {
                None
            } else if pending.quoted {
                Some(body)
            } else {
                expanded_here_document_body(&body)
            };
            if let Some(ShellToken::Redirection(redirection)) =
                self.tokens.get_mut(pending.token_index)
            {
                redirection.here_document = Some(HereDocumentBody {
                    literal,
                    range: body_start..body_end,
                });
            }
            self.index = after;
        }
    }

    fn word(&mut self) -> ShellWord {
        let start = self.index;
        let mut literal = Some(String::new());
        while self.index < self.bytes.len() {
            if let Some(end) = self.template_at(self.index) {
                literal = None;
                self.index = end;
                continue;
            }
            let byte = self.bytes[self.index];
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') || is_operator_byte(byte) {
                break;
            }
            match byte {
                b'\\' => {
                    match self.text[self.index + 1..].chars().next() {
                        Some('\n') => {}
                        Some(escaped) => {
                            if let Some(value) = &mut literal {
                                value.push(escaped);
                            }
                            self.index += escaped.len_utf8();
                        }
                        None => {}
                    }
                    self.index += 1;
                }
                b'\'' => {
                    let content_start = self.index + 1;
                    match self.text[content_start..].find('\'') {
                        Some(offset) => {
                            let content = &self.text[content_start..content_start + offset];
                            if self.holds_a_template(content_start..content_start + offset) {
                                literal = None;
                            } else if let Some(value) = &mut literal {
                                value.push_str(content);
                            }
                            self.index = content_start + offset + 1;
                        }
                        None => {
                            literal = None;
                            self.index = self.bytes.len();
                        }
                    }
                }
                b'"' => self.double_quoted(&mut literal),
                b'$' if self.bytes.get(self.index + 1) == Some(&b'\'') => {
                    self.ansi_c_quoted(&mut literal);
                }
                b'$' => {
                    if self.skip_expansion() {
                        literal = None;
                    } else {
                        if let Some(value) = &mut literal {
                            value.push('$');
                        }
                        self.index += 1;
                    }
                }
                b'`' => {
                    literal = None;
                    self.skip_backticks();
                }
                b'*' | b'?' | b'[' => {
                    literal = None;
                    self.index += 1;
                }
                b'~' if self.index == start => {
                    literal = None;
                    self.index += 1;
                }
                b'{' if self.is_brace_expansion_at_the_index() => {
                    literal = None;
                    self.index += 1;
                }
                _ => {
                    let character = self.text[self.index..].chars().next().unwrap_or('\0');
                    if let Some(value) = &mut literal {
                        value.push(character);
                    }
                    self.index += character.len_utf8().max(1);
                }
            }
        }
        ShellWord {
            literal,
            range: start..self.index,
        }
    }

    fn holds_a_template(&self, range: Range<usize>) -> bool {
        self.templates
            .iter()
            .any(|template| range.start <= template.start && template.start < range.end)
    }

    /// A brace starts an expansion when a `,` or `..` lies between it and a closing brace with
    /// no white space or `'` before that brace.
    fn is_brace_expansion_at_the_index(&mut self) -> bool {
        let lookahead = match self.brace_lookahead {
            Some(lookahead) if self.index < lookahead.boundary => lookahead,
            _ => {
                let lookahead = self.brace_lookahead_from_the_index();
                self.brace_lookahead = Some(lookahead);
                lookahead
            }
        };
        lookahead.closes_with_a_brace
            && lookahead
                .last_separator_end
                .is_some_and(|separator_end| separator_end > self.index + 1)
    }

    fn brace_lookahead_from_the_index(&self) -> BraceLookahead {
        let mut last_separator_end = None;
        let mut position = self.index;
        while let Some(character) = self.text[position..].chars().next() {
            if character == '}' || character.is_whitespace() || character == '\'' {
                return BraceLookahead {
                    boundary: position,
                    closes_with_a_brace: character == '}',
                    last_separator_end,
                };
            }
            if character == ',' {
                last_separator_end = Some(position + 1);
            } else if self.text[position..].starts_with("..") {
                last_separator_end = Some(position + 2);
            }
            position += character.len_utf8();
        }
        BraceLookahead {
            boundary: position,
            closes_with_a_brace: false,
            last_separator_end,
        }
    }

    fn double_quoted(&mut self, literal: &mut Option<String>) {
        self.index += 1;
        while self.index < self.bytes.len() {
            if let Some(end) = self.template_at(self.index) {
                *literal = None;
                self.index = end;
                continue;
            }
            match self.bytes[self.index] {
                b'"' => {
                    self.index += 1;
                    return;
                }
                b'\\' => {
                    let escaped = self.text[self.index + 1..].chars().next();
                    match escaped {
                        Some(character @ ('$' | '`' | '"' | '\\')) => {
                            if let Some(value) = literal {
                                value.push(character);
                            }
                            self.index += 2;
                        }
                        Some('\n') => self.index += 2,
                        Some(other) => {
                            if let Some(value) = literal {
                                value.push('\\');
                                value.push(other);
                            }
                            self.index += 1 + other.len_utf8();
                        }
                        None => self.index += 1,
                    }
                }
                b'$' => {
                    if self.skip_expansion() {
                        *literal = None;
                    } else {
                        if let Some(value) = literal {
                            value.push('$');
                        }
                        self.index += 1;
                    }
                }
                b'`' => {
                    *literal = None;
                    self.skip_backticks();
                }
                _ => {
                    let character = self.text[self.index..].chars().next().unwrap_or('\0');
                    if let Some(value) = literal {
                        value.push(character);
                    }
                    self.index += character.len_utf8().max(1);
                }
            }
        }
        *literal = None;
    }

    fn ansi_c_quoted(&mut self, literal: &mut Option<String>) {
        self.index += 2;
        let mut value = String::new();
        while self.index < self.bytes.len() {
            match self.bytes[self.index] {
                b'\'' => {
                    self.index += 1;
                    if let Some(existing) = literal {
                        existing.push_str(&value);
                    }
                    return;
                }
                b'\\' => {
                    let escaped = self.text[self.index + 1..].chars().next();
                    match escaped {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('r') => value.push('\r'),
                        Some(character @ ('\\' | '\'' | '"')) => value.push(character),
                        Some(_) => *literal = None,
                        None => {}
                    }
                    self.index += 1 + escaped.map_or(0, char::len_utf8);
                }
                _ => {
                    let character = self.text[self.index..].chars().next().unwrap_or('\0');
                    value.push(character);
                    self.index += character.len_utf8().max(1);
                }
            }
        }
        *literal = None;
    }

    fn skip_expansion(&mut self) -> bool {
        let Some(next) = self.bytes.get(self.index + 1).copied() else {
            return false;
        };
        match next {
            b'(' | b'{' => {
                let (opening, closing) = if next == b'(' {
                    (b'(', b')')
                } else {
                    (b'{', b'}')
                };
                let mut depth = 0;
                self.index += 1;
                while self.index < self.bytes.len() {
                    let byte = self.bytes[self.index];
                    if byte == opening {
                        depth += 1;
                    } else if byte == closing {
                        depth -= 1;
                        if depth == 0 {
                            self.index += 1;
                            return true;
                        }
                    } else if byte == b'\'' && opening == b'(' {
                        self.index += self.text[self.index + 1..]
                            .find('\'')
                            .map_or(0, |offset| offset + 1);
                    }
                    self.index += 1;
                }
                true
            }
            byte if byte.is_ascii_alphanumeric()
                || matches!(byte, b'_' | b'?' | b'#' | b'@' | b'*' | b'!' | b'$' | b'-') =>
            {
                self.index += 2;
                if byte.is_ascii_alphabetic() || byte == b'_' {
                    while self
                        .bytes
                        .get(self.index)
                        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    {
                        self.index += 1;
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn skip_backticks(&mut self) {
        self.index += 1;
        while self.index < self.bytes.len() {
            match self.bytes[self.index] {
                b'\\' => self.index = (self.index + 2).min(self.bytes.len()),
                b'`' => {
                    self.index += 1;
                    return;
                }
                _ => self.index += 1,
            }
        }
    }
}

fn expanded_here_document_body(body: &str) -> Option<String> {
    let mut value = String::new();
    let mut characters = body.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' => match characters.peek().copied() {
                Some(escaped @ ('$' | '`' | '\\')) => {
                    value.push(escaped);
                    characters.next();
                }
                Some('\n') => {
                    characters.next();
                }
                _ => value.push('\\'),
            },
            '$' if characters.peek().is_some_and(|next| {
                next.is_ascii_alphanumeric() || "_{(?#@*!$-".contains(*next)
            }) =>
            {
                return None;
            }
            '`' => return None,
            other => value.push(other),
        }
    }
    Some(value)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SimpleCommand {
    words: Vec<ShellWord>,
    redirections: Vec<Redirection>,
    opaque: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Simple(SimpleCommand),
    Group {
        commands: Vec<ListItem>,
        redirections: Vec<Redirection>,
        runs: GroupRuns,
    },
}

/// A function body runs each time a later command calls the function, which can be never.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupRuns {
    WhereItStands,
    WhenTheFunctionIsCalled,
    /// `( ... )` runs its commands in a child shell, and an `exit` there ends only that child.
    InASubshell,
}

/// `name()`, `function name` and `function name()` start a function definition before `{`.
fn is_function_header(command: &SimpleCommand) -> bool {
    if !command.redirections.is_empty() {
        return false;
    }
    match command.words.as_slice() {
        [name] => command.opaque && name.literal.is_some(),
        [keyword, name] => keyword.literal.as_deref() == Some("function") && name.literal.is_some(),
        _ => false,
    }
}

/// `name()` and `function name` declare a function. A later command of that name runs the
/// function, also when a builtin such as `echo` has the name.
///
/// - [Bash Reference Manual, Shell Functions][functions]
///
/// [functions]: https://www.gnu.org/software/bash/manual/html_node/Shell-Functions.html
fn declared_function_names(tokens: &[ShellToken]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let ShellToken::Word(word) = token else {
            continue;
        };
        let Some(literal) = word.literal.as_deref() else {
            continue;
        };
        let after_a_function_keyword = index.checked_sub(1).is_some_and(|before| {
            matches!(&tokens[before], ShellToken::Word(keyword) if keyword.literal.as_deref() == Some("function"))
        });
        let before_empty_parentheses = matches!(
            tokens.get(index + 1..index + 3),
            Some([
                ShellToken::OpeningParenthesis(_),
                ShellToken::ClosingParenthesis(_)
            ])
        );
        if (after_a_function_keyword || before_empty_parentheses)
            && !names.iter().any(|name| name == literal)
        {
            names.push(literal.to_owned());
        }
    }
    names
}

/// `&&` and `||` run the pipeline after them only when the one before them succeeds or fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListConnector {
    Sequence,
    AndOr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ListItem {
    pipeline: Vec<Command>,
    connector: ListConnector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Execution {
    Always,
    Conditionally,
}

/// Deeper groups read as words of the innermost group the reader follows.
const MOST_NESTED_GROUPS_THE_READER_FOLLOWS: usize = 64;

/// What ends a list of commands: the end of the script, the `}` of a group or the `)` of a
/// subshell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListEnd {
    EndOfScript,
    ClosingBrace,
    ClosingParenthesis,
}

fn commands(tokens: Vec<ShellToken>) -> Vec<ListItem> {
    let mut position = 0;
    command_list(&tokens, &mut position, 0, ListEnd::EndOfScript)
}

fn command_list(
    tokens: &[ShellToken],
    position: &mut usize,
    depth: usize,
    end: ListEnd,
) -> Vec<ListItem> {
    let mut items: Vec<ListItem> = Vec::new();
    let mut pipeline: Vec<Command> = Vec::new();
    let mut connector = ListConnector::Sequence;
    let mut current = SimpleCommand {
        words: Vec::new(),
        redirections: Vec::new(),
        opaque: false,
    };
    let finish = |current: &mut SimpleCommand, pipeline: &mut Vec<Command>| {
        if !current.words.is_empty() || !current.redirections.is_empty() || current.opaque {
            pipeline.push(Command::Simple(std::mem::replace(
                current,
                SimpleCommand {
                    words: Vec::new(),
                    redirections: Vec::new(),
                    opaque: false,
                },
            )));
        }
    };
    while *position < tokens.len() {
        match &tokens[*position] {
            ShellToken::Word(word)
                if depth < MOST_NESTED_GROUPS_THE_READER_FOLLOWS
                    && word.literal.as_deref() == Some("{")
                    && (is_function_header(&current)
                        || (current.words.is_empty() && current.redirections.is_empty())) =>
            {
                let header_on_the_line_before = current.words.is_empty()
                    && pipeline.is_empty()
                    && items.last().is_some_and(|item| {
                        item.connector == ListConnector::Sequence
                            && matches!(
                                item.pipeline.as_slice(),
                                [Command::Simple(header)] if is_function_header(header)
                            )
                    });
                if header_on_the_line_before {
                    items.pop();
                }
                let runs = if header_on_the_line_before || is_function_header(&current) {
                    GroupRuns::WhenTheFunctionIsCalled
                } else {
                    GroupRuns::WhereItStands
                };
                current = SimpleCommand {
                    words: Vec::new(),
                    redirections: Vec::new(),
                    opaque: false,
                };
                *position += 1;
                let inner = command_list(tokens, position, depth + 1, ListEnd::ClosingBrace);
                let mut redirections = Vec::new();
                while let Some(ShellToken::Redirection(redirection)) = tokens.get(*position) {
                    redirections.push(redirection.clone());
                    *position += 1;
                }
                pipeline.push(Command::Group {
                    commands: inner,
                    redirections,
                    runs,
                });
                continue;
            }
            ShellToken::Word(word)
                if end == ListEnd::ClosingBrace
                    && current.words.is_empty()
                    && word.literal.as_deref() == Some("}") =>
            {
                *position += 1;
                finish(&mut current, &mut pipeline);
                if !pipeline.is_empty() {
                    items.push(ListItem {
                        pipeline,
                        connector,
                    });
                }
                return items;
            }
            ShellToken::Word(word) => current.words.push(word.clone()),
            ShellToken::Redirection(redirection) => current.redirections.push(redirection.clone()),
            ShellToken::Pipe => finish(&mut current, &mut pipeline),
            ShellToken::Separator(separator) => {
                finish(&mut current, &mut pipeline);
                let joins = matches!(separator, ListSeparator::And | ListSeparator::Or);
                if !pipeline.is_empty() {
                    items.push(ListItem {
                        pipeline: std::mem::take(&mut pipeline),
                        connector,
                    });
                    connector = ListConnector::Sequence;
                }
                if joins {
                    connector = ListConnector::AndOr;
                }
            }
            ShellToken::OpeningParenthesis(_)
                if depth < MOST_NESTED_GROUPS_THE_READER_FOLLOWS
                    && current.words.is_empty()
                    && current.redirections.is_empty()
                    && !matches!(
                        tokens.get(*position + 1),
                        Some(ShellToken::OpeningParenthesis(_))
                    ) =>
            {
                *position += 1;
                let inner = command_list(tokens, position, depth + 1, ListEnd::ClosingParenthesis);
                let mut redirections = Vec::new();
                while let Some(ShellToken::Redirection(redirection)) = tokens.get(*position) {
                    redirections.push(redirection.clone());
                    *position += 1;
                }
                pipeline.push(Command::Group {
                    commands: inner,
                    redirections,
                    runs: GroupRuns::InASubshell,
                });
                continue;
            }
            ShellToken::ClosingParenthesis(_) if end == ListEnd::ClosingParenthesis => {
                *position += 1;
                finish(&mut current, &mut pipeline);
                if !pipeline.is_empty() {
                    items.push(ListItem {
                        pipeline,
                        connector,
                    });
                }
                return items;
            }
            ShellToken::OpeningParenthesis(_) => {
                let mut depth = 0;
                while *position < tokens.len() {
                    match tokens[*position] {
                        ShellToken::OpeningParenthesis(_) => depth += 1,
                        ShellToken::ClosingParenthesis(_) => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        ShellToken::Word(_)
                        | ShellToken::Redirection(_)
                        | ShellToken::Separator(_)
                        | ShellToken::Pipe => {}
                    }
                    *position += 1;
                }
                current.opaque = true;
            }
            ShellToken::ClosingParenthesis(_) => {
                current.opaque = true;
                finish(&mut current, &mut pipeline);
                if !pipeline.is_empty() {
                    items.push(ListItem {
                        pipeline: std::mem::take(&mut pipeline),
                        connector,
                    });
                    connector = ListConnector::Sequence;
                }
            }
        }
        *position += 1;
    }
    finish(&mut current, &mut pipeline);
    if !pipeline.is_empty() {
        items.push(ListItem {
            pipeline,
            connector,
        });
    }
    items
}

/// The `if`, loop and `case` commands that a pipeline opens and closes with its leading words.
fn compound_command_words(pipeline: &[Command]) -> (usize, usize) {
    let mut opens = 0;
    let mut closes = 0;
    for command in pipeline {
        let Command::Simple(command) = command else {
            continue;
        };
        for word in &command.words {
            let Some(literal) = word.literal.as_deref() else {
                break;
            };
            match literal {
                "if" | "while" | "until" | "for" | "case" | "select" => opens += 1,
                "fi" | "done" | "esac" => closes += 1,
                _ => {}
            }
            if !is_control_word(literal) {
                break;
            }
        }
    }
    (opens, closes)
}

const CONTROL_WORDS: [&str; 11] = [
    "if", "then", "else", "elif", "fi", "do", "done", "while", "until", "!", "time",
];

/// Commands that read, print or test the files that they name and leave their text as it is.
const COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS: [&str; 51] = [
    "cat",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "head",
    "tail",
    "wc",
    "test",
    "[",
    "[[",
    "echo",
    "printf",
    "ls",
    "stat",
    "file",
    "less",
    "more",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "source",
    ".",
    "touch",
    "realpath",
    "readlink",
    "basename",
    "dirname",
    "export",
    "local",
    "declare",
    "readonly",
    "unset",
    "cd",
    "true",
    ":",
    "jq",
    "cut",
    "tr",
    "uniq",
    "column",
    "xxd",
    "od",
    "hexdump",
    "nl",
    "tac",
    "chmod",
    "wait",
];

const COMMANDS_RUNNING_THEIR_ARGUMENTS: [&str; 9] = [
    "sudo", "env", "exec", "nohup", "timeout", "nice", "xargs", "stdbuf", "time",
];

/// A shell that runs the script after `-c`, such as `bash -c 'echo "$NAME"'`, reads variables in
/// text that the reader sees as a quoted argument. A shell without a script file operand reads
/// its commands from the standard input, such as a here-document.
///
/// - [Bash Reference Manual, Invoking Bash][invoking]
///
/// [invoking]: https://www.gnu.org/software/bash/manual/html_node/Invoking-Bash.html
const SHELLS_RUNNING_AN_ARGUMENT: [&str; 6] = ["bash", "sh", "zsh", "dash", "ksh", "mksh"];

const SILENT_BUILTINS: [&str; 18] = [
    "set", "shopt", "export", "readonly", "local", "declare", "typeset", "unset", "cd", ":",
    "true", "shift", "trap", "umask", "return", "esac", "source", ".",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum CommandOutput {
    Nothing,
    Text(WrittenText, Range<usize>),
    EndsTheScript,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OutputDestination {
    StandardOutput,
    RunnerFile(RunnerFile, RunnerFileWriteMode, Range<usize>),
    Elsewhere,
}

struct CommandEvaluator<'text, 'reading> {
    text: &'text str,
    dialect: ShellDialect,
    functions: Vec<String>,
    reading: &'reading mut ScriptReading,
}

impl CommandEvaluator<'_, '_> {
    fn declares_a_function(&self, name: &str) -> bool {
        self.functions.iter().any(|function| function == name)
    }

    /// Returns whether the script goes on after the list. A command that runs under a condition
    /// writes unknown text, and its `exit` leaves the rest of the script to run.
    fn evaluate_list(
        &mut self,
        items: &[ListItem],
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        let mut open_compound_commands = 0_usize;
        for item in items {
            let (opens, closes) = compound_command_words(&item.pipeline);
            open_compound_commands += opens;
            let item_execution = if execution == Execution::Conditionally
                || open_compound_commands > 0
                || item.connector == ListConnector::AndOr
            {
                Execution::Conditionally
            } else {
                Execution::Always
            };
            open_compound_commands = open_compound_commands.saturating_sub(closes);
            if !self.evaluate_pipeline(&item.pipeline, outer, item_execution)
                && item_execution == Execution::Always
            {
                return false;
            }
        }
        true
    }

    fn evaluate_pipeline(
        &mut self,
        pipeline: &[Command],
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        match pipeline {
            [Command::Simple(command)] => self.evaluate_simple(command, outer, execution),
            [
                Command::Group {
                    commands,
                    redirections,
                    runs,
                },
            ] => {
                let execution = match runs {
                    GroupRuns::WhereItStands | GroupRuns::InASubshell => execution,
                    GroupRuns::WhenTheFunctionIsCalled => Execution::Conditionally,
                };
                self.open_truncated_files(redirections, None, execution);
                let mut combined = outer.to_vec();
                combined.extend(redirections.iter().map(appending_instead_of_truncating));
                let goes_on = self.evaluate_list(commands, &combined, execution);
                goes_on || *runs == GroupRuns::InASubshell
            }
            [Command::Simple(producer), Command::Simple(tee)]
                if self.command_name(tee) == Some("tee") && !self.declares_a_function("tee") =>
            {
                self.flag_listings(producer);
                self.flag_listings(tee);
                self.write_through_file_arguments(producer);
                let (produced, range) = match self.output_of(producer) {
                    CommandOutput::Text(text, range) => (text, range),
                    CommandOutput::Nothing | CommandOutput::EndsTheScript => (
                        WrittenText::Literal(String::new()),
                        self.pipeline_range(pipeline),
                    ),
                };
                let reads_other_input = tee.redirections.iter().any(|redirection| {
                    matches!(
                        redirection.operator,
                        RedirectionOperator::Input
                            | RedirectionOperator::InputDuplicate
                            | RedirectionOperator::HereDocument
                            | RedirectionOperator::HereString
                    ) && redirection
                        .file_descriptor
                        .is_none_or(|descriptor| descriptor == 0)
                });
                let produced = if reads_other_input {
                    WrittenText::Unknown
                } else {
                    written_under(execution, produced)
                };
                let producer_target = self.own_runner_file_target(&producer.redirections);
                self.open_truncated_files(
                    &producer.redirections,
                    producer_target.as_ref(),
                    execution,
                );
                let text = match self.destination(&producer.redirections) {
                    Some(destination) => {
                        self.deliver(destination, produced, range.clone());
                        written_under(execution, WrittenText::Literal(String::new()))
                    }
                    None => produced,
                };
                let mut tee_targets = Vec::new();
                let mut appends = false;
                for word in tee.words.iter().skip(1) {
                    match word.literal.as_deref() {
                        Some("-a" | "--append") => appends = true,
                        Some(option) if option.starts_with('-') => {}
                        _ => tee_targets.push(word.clone()),
                    }
                }
                for target in tee_targets {
                    if let Some(file) = runner_file_of_word(self.text, &target) {
                        self.reading.write_runner_file(
                            file,
                            if appends {
                                RunnerFileWriteMode::Append
                            } else {
                                RunnerFileWriteMode::Truncate
                            },
                            text.clone(),
                            target.range.clone(),
                        );
                    }
                }
                let tee_target = self.own_runner_file_target(&tee.redirections);
                self.open_truncated_files(&tee.redirections, tee_target.as_ref(), execution);
                if text != WrittenText::Literal(String::new()) {
                    self.route(text, range, &tee.redirections, outer);
                }
                true
            }
            commands => {
                for command in commands {
                    if let Command::Simple(simple) = command {
                        self.flag_listings(simple);
                        self.write_through_file_arguments(simple);
                    }
                }
                let last_redirections: Vec<Redirection> = match commands.last() {
                    Some(Command::Simple(simple)) => simple.redirections.clone(),
                    Some(Command::Group { redirections, .. }) => redirections.clone(),
                    None => Vec::new(),
                };
                let last_target = self.own_runner_file_target(&last_redirections);
                for (position, command) in commands.iter().enumerate() {
                    let redirections = match command {
                        Command::Simple(simple) => &simple.redirections,
                        Command::Group { redirections, .. } => redirections,
                    };
                    let receiving_target = if position + 1 == commands.len() {
                        last_target.clone()
                    } else {
                        let own = self.destination(redirections);
                        let target = self.own_runner_file_target(redirections);
                        if let Some(destination) = own {
                            self.deliver(
                                destination,
                                WrittenText::Unknown,
                                self.pipeline_range(std::slice::from_ref(command)),
                            );
                        }
                        target
                    };
                    self.open_truncated_files(redirections, receiving_target.as_ref(), execution);
                }
                let range = self.pipeline_range(commands);
                self.route(WrittenText::Unknown, range, &last_redirections, outer);
                true
            }
        }
    }

    fn pipeline_range(&self, commands: &[Command]) -> Range<usize> {
        let ranges: Vec<Range<usize>> = commands
            .iter()
            .filter_map(|command| match command {
                Command::Simple(simple) => simple.words.first().map(|word| word.range.clone()),
                Command::Group { .. } => None,
            })
            .collect();
        ranges.first().map_or(0..0, |first| first.clone())
    }

    fn evaluate_simple(
        &mut self,
        command: &SimpleCommand,
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        self.flag_listings(command);
        self.write_through_file_arguments(command);
        self.write_through_exec_redirections(command);
        if self.command_name(command) == Some("set") && enables_noexec(self.arguments(command)) {
            return false;
        }
        let output = self.output_of(command);
        let receiving_target = match output {
            CommandOutput::Text(..) => self.own_runner_file_target(&command.redirections),
            CommandOutput::Nothing | CommandOutput::EndsTheScript => None,
        };
        self.open_truncated_files(&command.redirections, receiving_target.as_ref(), execution);
        match output {
            CommandOutput::Nothing => true,
            CommandOutput::EndsTheScript => false,
            CommandOutput::Text(text, range) => {
                self.route(
                    written_under(execution, text),
                    range,
                    &command.redirections,
                    outer,
                );
                true
            }
        }
    }

    fn route(
        &mut self,
        text: WrittenText,
        range: Range<usize>,
        redirections: &[Redirection],
        outer: &[Redirection],
    ) {
        let destination = match self.destination(redirections) {
            Some(destination) => destination,
            None => self
                .destination(outer)
                .unwrap_or(OutputDestination::StandardOutput),
        };
        self.deliver(destination, text, range);
    }

    fn deliver(&mut self, destination: OutputDestination, text: WrittenText, range: Range<usize>) {
        match destination {
            OutputDestination::StandardOutput => self.reading.print(text, range),
            OutputDestination::RunnerFile(file, mode, target) => {
                self.reading.write_runner_file(file, mode, text, target);
            }
            OutputDestination::Elsewhere => {}
        }
    }

    fn own_runner_file_target(&self, redirections: &[Redirection]) -> Option<Range<usize>> {
        match self.destination(redirections) {
            Some(OutputDestination::RunnerFile(_, _, target)) => Some(target),
            Some(OutputDestination::StandardOutput | OutputDestination::Elsewhere) | None => None,
        }
    }

    /// Bash truncates the file of each `>` and `&>` when it sets up the command, also when the
    /// command writes nothing there.
    fn open_truncated_files(
        &mut self,
        redirections: &[Redirection],
        receiving_target: Option<&Range<usize>>,
        execution: Execution,
    ) {
        for redirection in redirections {
            if !matches!(
                redirection.operator,
                RedirectionOperator::Output | RedirectionOperator::BothOutputs
            ) {
                continue;
            }
            let Some(target) = &redirection.target else {
                continue;
            };
            let Some(file) = runner_file_of_word(self.text, target) else {
                continue;
            };
            if receiving_target == Some(&target.range) {
                continue;
            }
            self.reading.write_runner_file(
                file,
                RunnerFileWriteMode::Truncate,
                written_under(execution, WrittenText::Literal(String::new())),
                target.range.clone(),
            );
        }
    }

    fn destination(&self, redirections: &[Redirection]) -> Option<OutputDestination> {
        let mut destination = None;
        for redirection in redirections {
            let to_standard_output = matches!(redirection.file_descriptor, None | Some(1));
            let mode = match redirection.operator {
                RedirectionOperator::Output | RedirectionOperator::BothOutputs => {
                    RunnerFileWriteMode::Truncate
                }
                RedirectionOperator::Append | RedirectionOperator::BothOutputsAppended => {
                    RunnerFileWriteMode::Append
                }
                RedirectionOperator::OutputDuplicate if to_standard_output => {
                    destination = Some(OutputDestination::Elsewhere);
                    continue;
                }
                RedirectionOperator::OutputDuplicate
                | RedirectionOperator::Input
                | RedirectionOperator::InputDuplicate
                | RedirectionOperator::HereDocument
                | RedirectionOperator::HereString => continue,
            };
            let both = matches!(
                redirection.operator,
                RedirectionOperator::BothOutputs | RedirectionOperator::BothOutputsAppended
            );
            if !to_standard_output && !both {
                continue;
            }
            destination = Some(
                match redirection
                    .target
                    .as_ref()
                    .and_then(|target| runner_file_of_word(self.text, target).zip(Some(target)))
                {
                    Some((file, target)) => {
                        OutputDestination::RunnerFile(file, mode, target.range.clone())
                    }
                    None => OutputDestination::Elsewhere,
                },
            );
        }
        destination
    }

    fn command_name<'command>(&self, command: &'command SimpleCommand) -> Option<&'command str> {
        command
            .words
            .iter()
            .map(|word| word.literal.as_deref())
            .find(|word| !word.is_some_and(is_assignment) && !word.is_some_and(is_control_word))
            .flatten()
    }

    fn arguments<'command>(&self, command: &'command SimpleCommand) -> &'command [ShellWord] {
        let position = command
            .words
            .iter()
            .position(|word| {
                !word.literal.as_deref().is_some_and(is_assignment)
                    && !word.literal.as_deref().is_some_and(is_control_word)
            })
            .unwrap_or(command.words.len());
        command.words.get(position + 1..).unwrap_or(&[])
    }

    fn flag_listings(&mut self, command: &SimpleCommand) {
        let Some(first) = command.words.first() else {
            return;
        };
        let name = self.command_name(command);
        let arguments = self.arguments(command);
        let only_options = arguments.iter().all(|word| {
            word.literal
                .as_deref()
                .is_some_and(|word| word.starts_with('-'))
        });
        let range = first.range.start
            ..command
                .words
                .last()
                .map_or(first.range.end, |word| word.range.end);
        let is_a_shell = |word: Option<&str>| {
            word.is_some_and(|word| SHELLS_RUNNING_AN_ARGUMENT.contains(&word))
        };
        let shell_arguments = if is_a_shell(name) {
            Some(arguments)
        } else if name.is_some_and(|name| COMMANDS_RUNNING_THEIR_ARGUMENTS.contains(&name)) {
            arguments
                .iter()
                .position(|word| is_a_shell(word.literal.as_deref()))
                .map(|position| &arguments[position + 1..])
        } else {
            None
        };
        let runs_a_script_from_this_text = shell_arguments.is_some_and(|arguments| {
            let passes_a_script = arguments.iter().any(|word| {
                word.literal.as_deref().is_some_and(|option| {
                    option.starts_with('-') && !option.starts_with("--") && option.contains('c')
                })
            });
            passes_a_script || !names_a_script_file(arguments)
        });
        if runs_a_script_from_this_text || name == Some("eval") {
            self.reading
                .unlisted(UnlistedEnvironmentReadForm::EvaluatedCode, range.clone());
            for file in RunnerFile::ALL {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    range.clone(),
                );
            }
            return;
        }
        match name {
            Some("printenv") if arguments.iter().any(|word| word.literal.is_none()) => self
                .reading
                .unlisted(UnlistedEnvironmentReadForm::ComputedName, range),
            Some("env" | "printenv") if only_options => {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::EnvironmentListingCommand,
                    range,
                );
            }
            Some(builtin) if lists_variables(builtin, arguments) => {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::EnvironmentListingCommand,
                    range,
                );
            }
            Some("envsubst") => self
                .reading
                .unlisted(UnlistedEnvironmentReadForm::ComputedName, range),
            Some("compgen") => self.reading.unlisted(
                UnlistedEnvironmentReadForm::EnvironmentListingCommand,
                range,
            ),
            Some("unset")
                if arguments.iter().any(|word| {
                    word.literal.as_deref() != Some(&self.text[word.range.clone()])
                }) =>
            {
                self.reading
                    .unlisted(UnlistedEnvironmentReadForm::UnsetOfAComputedName, range);
            }
            Some(builtin @ ("read" | "mapfile" | "readarray"))
                if assigned_names(self.text, builtin, arguments).is_empty() =>
            {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::ImplicitAssignment {
                        command: builtin.to_owned(),
                        variable: if builtin == "read" {
                            "REPLY"
                        } else {
                            "MAPFILE"
                        },
                    },
                    range,
                );
            }
            Some(builtin)
                if assigned_names(self.text, builtin, arguments)
                    .into_iter()
                    .any(|name| !is_a_name_as_written(&self.text[name])) =>
            {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::AssignmentToAComputedName(builtin.to_owned()),
                    range,
                );
            }
            _ => {}
        }
    }

    /// A command outside [`COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS`] that names a runner file
    /// as an argument, such as `cp`, `sed -i` or `curl -o`, writes unknown text to it.
    fn write_through_file_arguments(&mut self, command: &SimpleCommand) {
        let Some(name) = self.command_name(command) else {
            return;
        };
        if COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS.contains(&name)
            && !self.declares_a_function(name)
        {
            return;
        }
        for argument in self.arguments(command) {
            if let Some(file) = runner_file_of_word(self.text, argument) {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    argument.range.clone(),
                );
            }
        }
    }

    /// `exec` without a command keeps its redirections for the rest of the script, so later
    /// commands write through descriptors that the reader does not follow.
    fn write_through_exec_redirections(&mut self, command: &SimpleCommand) {
        if self.command_name(command) != Some("exec") || !self.arguments(command).is_empty() {
            return;
        }
        for redirection in &command.redirections {
            let Some(target) = &redirection.target else {
                continue;
            };
            if let Some(file) = runner_file_of_word(self.text, target) {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    target.range.clone(),
                );
            }
        }
    }

    fn output_of(&self, command: &SimpleCommand) -> CommandOutput {
        let first_range = command
            .words
            .first()
            .map_or(0..0, |word| word.range.clone());
        if command.opaque {
            return CommandOutput::Text(WrittenText::Unknown, first_range);
        }
        let Some(name_word) = command.words.iter().find(|word| {
            !word.literal.as_deref().is_some_and(is_assignment)
                && !word.literal.as_deref().is_some_and(is_control_word)
        }) else {
            let substitutes = command.words.iter().any(|word| {
                self.text[word.range.clone()].contains("$(")
                    || self.text[word.range.clone()].contains('`')
            });
            return if substitutes {
                CommandOutput::Text(WrittenText::Unknown, first_range)
            } else {
                CommandOutput::Nothing
            };
        };
        let Some(name) = name_word.literal.as_deref() else {
            return CommandOutput::Text(WrittenText::Unknown, name_word.range.clone());
        };
        if self.declares_a_function(name) {
            return CommandOutput::Text(WrittenText::Unknown, name_word.range.clone());
        }
        let arguments = self.arguments(command);
        match name {
            "echo" => self.echo_output(arguments, &name_word.range),
            "printf" => self.printf_output(arguments, &name_word.range),
            "cat" => self.cat_output(command, arguments, &name_word.range),
            "exit" => CommandOutput::EndsTheScript,
            "for" | "case" | "select" | "function" | "fi" | "done" | "esac" | "then" | "else"
            | "do" => CommandOutput::Nothing,
            builtin if lists_variables(builtin, arguments) => {
                CommandOutput::Text(WrittenText::Unknown, name_word.range.clone())
            }
            builtin if SILENT_BUILTINS.contains(&builtin) => CommandOutput::Nothing,
            _ => CommandOutput::Text(WrittenText::Unknown, name_word.range.clone()),
        }
    }

    fn echo_output(&self, arguments: &[ShellWord], name_range: &Range<usize>) -> CommandOutput {
        let mut newline = true;
        let mut escapes = self.dialect == ShellDialect::Sh;
        let mut words = arguments;
        while let Some((first, rest)) = words.split_first() {
            match first.literal.as_deref() {
                Some(option)
                    if option.len() > 1
                        && option.starts_with('-')
                        && option[1..]
                            .chars()
                            .all(|flag| matches!(flag, 'n' | 'e' | 'E')) =>
                {
                    for flag in option[1..].chars() {
                        match flag {
                            'n' => newline = false,
                            'e' => escapes = true,
                            _ => escapes = false,
                        }
                    }
                    words = rest;
                }
                _ => break,
            }
        }
        let range = argument_range(words, name_range);
        let mut text = String::new();
        for (index, word) in words.iter().enumerate() {
            let Some(value) = &word.literal else {
                return CommandOutput::Text(WrittenText::Unknown, range);
            };
            if index > 0 {
                text.push(' ');
            }
            if escapes {
                match decoded_backslash_escapes(value) {
                    Some(DecodedEscapes::Complete(decoded)) => text.push_str(&decoded),
                    Some(DecodedEscapes::OutputStops(decoded)) => {
                        text.push_str(&decoded);
                        return CommandOutput::Text(WrittenText::Literal(text), range);
                    }
                    None => return CommandOutput::Text(WrittenText::Unknown, range),
                }
            } else {
                text.push_str(value);
            }
        }
        if newline {
            text.push('\n');
        }
        CommandOutput::Text(WrittenText::Literal(text), range)
    }

    fn printf_output(&self, arguments: &[ShellWord], name_range: &Range<usize>) -> CommandOutput {
        let range = argument_range(arguments, name_range);
        let unknown = CommandOutput::Text(WrittenText::Unknown, range.clone());
        let Some((format, values)) = arguments.split_first() else {
            return unknown;
        };
        if format
            .literal
            .as_deref()
            .is_some_and(|format| format.starts_with('-'))
        {
            return if format.literal.as_deref() == Some("-v") {
                CommandOutput::Nothing
            } else {
                unknown
            };
        }
        let Some(format) = &format.literal else {
            return unknown;
        };
        let Some(values) = values
            .iter()
            .map(|word| word.literal.clone())
            .collect::<Option<Vec<String>>>()
        else {
            return unknown;
        };
        match printf_text(format, &values) {
            Some(text) => CommandOutput::Text(WrittenText::Literal(text), range),
            None => unknown,
        }
    }

    fn cat_output(
        &self,
        command: &SimpleCommand,
        arguments: &[ShellWord],
        name_range: &Range<usize>,
    ) -> CommandOutput {
        let reads_standard_input = arguments
            .iter()
            .all(|word| word.literal.as_deref() == Some("-"));
        let input = command.redirections.iter().rev().find(|redirection| {
            matches!(
                redirection.operator,
                RedirectionOperator::HereDocument
                    | RedirectionOperator::HereString
                    | RedirectionOperator::Input
                    | RedirectionOperator::InputDuplicate
            ) && matches!(redirection.file_descriptor, None | Some(0))
        });
        match (reads_standard_input, input) {
            (
                true,
                Some(Redirection {
                    operator: RedirectionOperator::HereDocument,
                    here_document: Some(body),
                    ..
                }),
            ) => CommandOutput::Text(
                body.literal
                    .clone()
                    .map_or(WrittenText::Unknown, WrittenText::Literal),
                body.range.clone(),
            ),
            (
                true,
                Some(Redirection {
                    operator: RedirectionOperator::HereString,
                    target: Some(word),
                    ..
                }),
            ) => CommandOutput::Text(
                word.literal
                    .clone()
                    .map_or(WrittenText::Unknown, |mut text| {
                        text.push('\n');
                        WrittenText::Literal(text)
                    }),
                word.range.clone(),
            ),
            (
                true,
                Some(Redirection {
                    operator: RedirectionOperator::Input,
                    target: Some(word),
                    ..
                }),
            ) if word.literal.as_deref() == Some("/dev/null") => CommandOutput::Nothing,
            _ => CommandOutput::Text(WrittenText::Unknown, name_range.clone()),
        }
    }
}

fn appending_instead_of_truncating(redirection: &Redirection) -> Redirection {
    let operator = match redirection.operator {
        RedirectionOperator::Output => RedirectionOperator::Append,
        RedirectionOperator::BothOutputs => RedirectionOperator::BothOutputsAppended,
        unchanged @ (RedirectionOperator::Append
        | RedirectionOperator::OutputDuplicate
        | RedirectionOperator::BothOutputsAppended
        | RedirectionOperator::Input
        | RedirectionOperator::InputDuplicate
        | RedirectionOperator::HereDocument
        | RedirectionOperator::HereString) => unchanged,
    };
    Redirection {
        operator,
        ..redirection.clone()
    }
}

/// `set -n` and `set -o noexec` make the shell read the rest of the script without running it.
///
/// - [Bash Reference Manual, The Set Builtin][set]
///
/// [set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
fn enables_noexec(arguments: &[ShellWord]) -> bool {
    arguments.iter().enumerate().any(|(index, word)| {
        let Some(option) = word.literal.as_deref() else {
            return false;
        };
        let short_flags = option
            .strip_prefix('-')
            .filter(|flags| !flags.starts_with('-'));
        short_flags.is_some_and(|flags| flags.contains('n') && !flags.contains('o'))
            || (option == "-o"
                && arguments
                    .get(index + 1)
                    .and_then(|next| next.literal.as_deref())
                    == Some("noexec"))
    })
}

fn written_under(execution: Execution, text: WrittenText) -> WrittenText {
    match execution {
        Execution::Always => text,
        Execution::Conditionally => WrittenText::Unknown,
    }
}

fn argument_range(arguments: &[ShellWord], name_range: &Range<usize>) -> Range<usize> {
    match (arguments.first(), arguments.last()) {
        (Some(first), Some(last)) => first.range.start..last.range.end,
        _ => name_range.clone(),
    }
}

fn is_assignment(word: &str) -> bool {
    let Some(equals) = word.find('=') else {
        return false;
    };
    let name = word[..equals].strip_suffix('+').unwrap_or(&word[..equals]);
    !name.is_empty()
        && name
            .bytes()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// `set` without arguments, `export` and `readonly` with `-p` or nothing, and `declare` and
/// `typeset` without names print variables. `set -eu` and `set -o pipefail` change options.
fn lists_variables(builtin: &str, arguments: &[ShellWord]) -> bool {
    let options: Option<Vec<&str>> = arguments
        .iter()
        .map(|word| word.literal.as_deref().filter(|word| word.starts_with('-')))
        .collect();
    match (builtin, options) {
        ("set", _) => arguments.is_empty(),
        ("export" | "readonly", Some(options)) => options.is_empty() || options.contains(&"-p"),
        ("declare" | "typeset", Some(_)) => true,
        _ => false,
    }
}

/// The Bash builtins that assign the variables their operands name, with the options of each that
/// take an argument.
///
/// - [Bash Reference Manual, Bash Builtin Commands][builtins]
///
/// [builtins]: https://www.gnu.org/software/bash/manual/html_node/Bash-Builtins.html
const COMMANDS_ASSIGNING_NAMED_VARIABLES: [(&str, &str); 10] = [
    ("read", "adinNptu"),
    ("declare", ""),
    ("typeset", ""),
    ("export", ""),
    ("local", ""),
    ("readonly", ""),
    ("getopts", ""),
    ("mapfile", "dnOsuCc"),
    ("readarray", "dnOsuCc"),
    ("printf", "v"),
];

fn assigned_names(text: &str, builtin: &str, arguments: &[ShellWord]) -> Vec<Range<usize>> {
    let Some((_, options_with_an_argument)) = COMMANDS_ASSIGNING_NAMED_VARIABLES
        .iter()
        .find(|(name, _)| *name == builtin)
    else {
        return Vec::new();
    };
    let mut names: Vec<Range<usize>> = Vec::new();
    let mut operands: Vec<Range<usize>> = Vec::new();
    let mut index = 0;
    let mut options_end = false;
    while let Some(word) = arguments.get(index) {
        index += 1;
        let option = word
            .literal
            .as_deref()
            .filter(|literal| !options_end && literal.starts_with('-') && *literal != "-");
        let Some(option) = option else {
            operands.push(word.range.clone());
            options_end = true;
            continue;
        };
        if option == "--" {
            options_end = true;
            continue;
        }
        let Some(position) = option[1..]
            .find(|letter| options_with_an_argument.contains(letter))
            .map(|position| position + 1)
        else {
            continue;
        };
        let names_a_variable = matches!(
            (builtin, &option[position..=position]),
            ("read", "a") | ("printf", "v")
        );
        let argument = if position + 1 < option.len() {
            let written_as_its_literal = text[word.range.clone()] == *option;
            Some(if written_as_its_literal {
                word.range.start + position + 1..word.range.end
            } else {
                word.range.clone()
            })
        } else {
            index += 1;
            arguments.get(index - 1).map(|word| word.range.clone())
        };
        if names_a_variable {
            names.extend(argument);
        }
    }
    match builtin {
        "printf" => {}
        "getopts" => names.extend(operands.get(1).cloned()),
        "mapfile" | "readarray" => names.extend(operands.pop()),
        _ => names.extend(operands),
    }
    names
}

fn is_a_name_as_written(written: &str) -> bool {
    let name_end = written.find(['=', '[']).unwrap_or(written.len());
    let name = &written[..name_end];
    let name = name.strip_suffix('+').unwrap_or(name);
    name.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn names_a_script_file(shell_arguments: &[ShellWord]) -> bool {
    let mut skips_the_next_word = false;
    for word in shell_arguments {
        if std::mem::take(&mut skips_the_next_word) {
            continue;
        }
        match word.literal.as_deref() {
            Some("-o" | "+o" | "-O" | "+O") => skips_the_next_word = true,
            Some(option) if option.starts_with('-') || option.starts_with('+') => {}
            Some(_) | None => return true,
        }
    }
    false
}

fn is_control_word(word: &str) -> bool {
    CONTROL_WORDS.contains(&word)
}

fn runner_file_of_word(text: &str, word: &ShellWord) -> Option<RunnerFile> {
    let raw = &text[word.range.clone()];
    let unquoted = raw
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(raw);
    let name = unquoted.strip_prefix('$')?;
    let name = name
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .unwrap_or(name);
    RunnerFile::named(name)
}

enum DecodedEscapes {
    Complete(String),
    /// `\c` in the text of `echo` or of a `printf` `%b` argument ends all output of the command.
    OutputStops(String),
}

fn decoded_backslash_escapes(value: &str) -> Option<DecodedEscapes> {
    let mut decoded = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            decoded.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => decoded.push('\n'),
            Some('t') => decoded.push('\t'),
            Some('r') => decoded.push('\r'),
            Some('\\') => decoded.push('\\'),
            Some('c') => return Some(DecodedEscapes::OutputStops(decoded)),
            Some(_) => return None,
            None => decoded.push('\\'),
        }
    }
    Some(DecodedEscapes::Complete(decoded))
}

fn printf_text(format: &str, values: &[String]) -> Option<String> {
    let mut text = String::new();
    let mut remaining = values.iter();
    loop {
        let mut characters = format.chars().peekable();
        let mut conversions = 0;
        while let Some(character) = characters.next() {
            match character {
                '\\' => match characters.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some('r') => text.push('\r'),
                    Some('\\') => text.push('\\'),
                    Some('"') => text.push('"'),
                    Some('\'') => text.push('\''),
                    Some(_) => return None,
                    None => text.push('\\'),
                },
                '%' => match characters.next() {
                    Some('%') => text.push('%'),
                    Some('s') => {
                        conversions += 1;
                        if let Some(value) = remaining.next() {
                            text.push_str(value);
                        }
                    }
                    Some('b') => {
                        conversions += 1;
                        if let Some(value) = remaining.next() {
                            match decoded_backslash_escapes(value)? {
                                DecodedEscapes::Complete(decoded) => text.push_str(&decoded),
                                DecodedEscapes::OutputStops(decoded) => {
                                    text.push_str(&decoded);
                                    return Some(text);
                                }
                            }
                        }
                    }
                    _ => return None,
                },
                other => text.push(other),
            }
        }
        if conversions == 0 || remaining.len() == 0 {
            break;
        }
    }
    Some(text)
}
