use std::ops::Range;

use rshellcheck_core::parser::ParseNote;
use rshellcheck_core::{Severity, Shell};

use crate::rshellcheck_run::byte_offset_of;

const PARSED_CONSTRUCT: i64 = 1073;
const ENCLOSING_CONSTRUCT: i64 = 1009;
const PARSE_FAILURE: i64 = 1072;

/// ShellCheck reports these where it stops before the end of a script that it read up to there.
const UNREAD_REST_OF_THE_SCRIPT: [i64; 3] = [1070, 1088, 1089];

/// Notes that repeat another note of the same parse failure from the other end of the construct.
const SECOND_HALVES: [i64; 3] = [1047, 1050, 1062];

/// Lines that resemble the end of a here document and lack its exact form.
const NEARLY_HERE_DOCUMENT_ENDS: [i64; 6] = [1039, 1040, 1119, 1120, 1121, 1122];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellSyntaxError {
    pub(crate) byte_range: Range<usize>,
    pub(crate) code: i64,
    pub(crate) severity: Severity,
    pub(crate) statement: String,
    pub(crate) help: Option<String>,
}

impl ShellSyntaxError {
    fn new(code: i64, byte_range: Range<usize>, statement: impl Into<String>) -> Self {
        Self {
            byte_range,
            code,
            severity: Severity::ErrorC,
            statement: statement.into(),
            help: None,
        }
    }

    fn with_help(self, help: impl Into<String>) -> Self {
        Self {
            help: Some(help.into()),
            ..self
        }
    }

    fn lowered_to_a_warning(self) -> Self {
        Self {
            severity: Severity::WarningC,
            ..self
        }
    }
}

pub(crate) fn stops_the_parser(note: &ParseNote) -> bool {
    note.code == PARSE_FAILURE || UNREAD_REST_OF_THE_SCRIPT.contains(&note.code)
}

/// One finding for the notes that ShellCheck writes about one parse failure.
pub(crate) fn shell_syntax_error(
    text: &str,
    shell: Shell,
    notes: &[ParseNote],
) -> Option<ShellSyntaxError> {
    let failure = ParseFailure { text, shell, notes };
    failure
        .here_document_without_an_end()
        .or_else(|| failure.shellcheck_directive())
        .or_else(|| failure.token_that_starts_no_command())
        .or_else(|| failure.incomplete_compound_command())
        .or_else(|| failure.problem_in_the_words_of_shellcheck())
        .or_else(|| failure.unclosed_delimiter())
        .or_else(|| failure.missing_operand())
        .or_else(|| failure.unexpected_text())
}

struct ParseFailure<'script> {
    text: &'script str,
    shell: Shell,
    notes: &'script [ParseNote],
}

impl<'script> ParseFailure<'script> {
    fn note(&self, code: i64) -> Option<(&'script ParseNote, usize)> {
        let note = self.notes.iter().find(|note| note.code == code)?;
        Some((note, byte_offset_of(self.text, &note.start)?))
    }

    fn construct(&self, code: i64, introduction: &str) -> Option<(&'script str, usize)> {
        let (note, offset) = self.note(code)?;
        let name = note.message.strip_prefix(introduction)?;
        let name = name
            .strip_suffix(". Fix to allow more checks.")
            .or_else(|| name.strip_suffix('.'))?;
        Some((name, offset))
    }

    fn parsed_construct(&self) -> Option<(&'script str, usize)> {
        self.construct(PARSED_CONSTRUCT, "Couldn't parse this ")
    }

    fn enclosing_construct(&self) -> Option<(&'script str, usize)> {
        self.construct(
            ENCLOSING_CONSTRUCT,
            "The mentioned syntax error was in this ",
        )
    }

    fn rest(&self, offset: usize) -> &'script str {
        self.text.get(offset..).unwrap_or_default()
    }

    fn token_range(&self, offset: usize) -> Range<usize> {
        offset..offset + first_token(self.rest(offset)).len()
    }

    fn shell_stops_here(&self, statement: &str) -> String {
        let shell = if self.shell == Shell::Sh {
            "sh"
        } else {
            "bash"
        };
        format!("{statement}, {shell} stops here")
    }

    fn here_document_without_an_end(&self) -> Option<ShellSyntaxError> {
        let (_, start) = self
            .parsed_construct()
            .filter(|(name, _)| *name == "here document")?;
        let end_token = here_document_end_token(self.rest(start))?;
        let nearly_an_end = NEARLY_HERE_DOCUMENT_ENDS
            .iter()
            .find_map(|code| Some((*code, self.note(*code)?.1)));
        let error = if let Some((code, offset)) = nearly_an_end {
            let line_start = self.text[..offset].rfind('\n').map_or(0, |index| index + 1);
            let line = self.rest(line_start).lines().next().unwrap_or_default();
            let indentation = line.len() - line.trim_start().len();
            ShellSyntaxError::new(
                code,
                line_start + indentation..line_start + line.trim_end().len(),
                "this line doesn't end the here document, the rest of the script becomes its text",
            )
            .with_help(format!(
                "write \"{end_token}\" alone on its line, without spaces around it"
            ))
        } else {
            ShellSyntaxError::new(
                1044,
                self.token_range(start),
                "no line ends this here document, the rest of the script becomes its text",
            )
            .with_help(format!("add a line that holds only \"{end_token}\""))
        };
        Some(error.lowered_to_a_warning())
    }

    fn shellcheck_directive(&self) -> Option<ShellSyntaxError> {
        let (_, start) = self
            .parsed_construct()
            .filter(|(name, _)| *name == "shellcheck directive")?;
        let line = self.rest(start).lines().next().unwrap_or_default();
        Some(
            ShellSyntaxError::new(
                PARSE_FAILURE,
                start..start + line.trim_end().len(),
                "ShellCheck can't read this directive, so it checks nothing in this script",
            )
            .lowered_to_a_warning(),
        )
    }

    fn token_that_starts_no_command(&self) -> Option<ShellSyntaxError> {
        let (code, offset) = UNREAD_REST_OF_THE_SCRIPT
            .iter()
            .find_map(|code| Some((*code, self.note(*code)?.1)))?;
        let token = first_token(self.rest(offset));
        let error = |statement: String| {
            ShellSyntaxError::new(
                code,
                offset..offset + token.len(),
                self.shell_stops_here(&statement),
            )
        };
        Some(match token {
            "&&" | "||" | "|" | "|&" => error(format!("a line can't start with \"{token}\""))
                .with_help(format!("put \"{token}\" at the end of the line before")),
            ";;" | ";&" | ";;&" => error(format!("\"{token}\" only ends a branch of a \"case\"")),
            "(" => error("\"(\" isn't valid here".to_owned())
                .with_help("quote it to use it as text".to_owned()),
            _ => match opening_of(token) {
                Some(opening) => error(format!("this \"{token}\" has no {opening} before it")),
                None => error(format!("\"{token}\" isn't valid here")),
            },
        })
    }

    fn incomplete_compound_command(&self) -> Option<ShellSyntaxError> {
        let at = |code: i64, offset: usize, statement: &str| {
            ShellSyntaxError::new(
                code,
                self.token_range(offset),
                self.shell_stops_here(statement),
            )
        };
        if let Some((_, offset)) = self.note(1075) {
            return Some(
                at(
                    1075,
                    offset,
                    "\"else if\" starts a second \"if\" that has no \"fi\"",
                )
                .with_help("write \"elif\""),
            );
        }
        if let Some((_, offset)) = self.note(1046) {
            return Some(at(1046, offset, "this \"if\" has no \"fi\""));
        }
        if let Some((_, offset)) = self.note(1061) {
            return Some(at(1061, offset, "this \"do\" has no \"done\""));
        }
        if let Some((_, offset)) = self.note(1049) {
            let keyword = first_token(self.rest(offset));
            return Some(at(
                1049,
                offset,
                &format!("this \"{keyword}\" has no \"then\""),
            ));
        }
        if let Some((code, offset)) = self.loop_without_do() {
            let keyword = first_token(self.rest(offset));
            return Some(at(
                code,
                offset,
                &format!("this \"{keyword}\" has no \"do\""),
            ));
        }
        if let Some((case_start, code)) = self.case_without_esac() {
            return Some(at(code, case_start, "this \"case\" has no \"esac\""));
        }
        if let Some((_, offset)) = self.note(1074) {
            let line_start = self.text[..offset].rfind('\n').map_or(0, |index| index + 1);
            let indentation = self.text[line_start..offset].len()
                - self.text[line_start..offset].trim_start().len();
            return Some(ShellSyntaxError::new(
                1074,
                line_start + indentation..self.token_range(offset).end,
                self.shell_stops_here("the \"case\" branch before this one has no \";;\""),
            ));
        }
        if let Some((_, offset)) = self.note(1085) {
            return Some(
                at(
                    1085,
                    offset,
                    "this branch of the \"case\" has no \")\" after its pattern",
                )
                .with_help("end the branch before it with \";;\" after its last command"),
            );
        }
        if let Some((code, opening)) = self.opening_without_a_command() {
            let word = &self.text[opening.clone()];
            return Some(
                ShellSyntaxError::new(
                    code,
                    opening,
                    self.shell_stops_here(&format!("\"{word}\" has no command after it")),
                )
                .with_help("write \"true\" where nothing should run"),
            );
        }
        self.note(1064)?;
        let (_, offset) = [self.parsed_construct(), self.enclosing_construct()]
            .into_iter()
            .flatten()
            .find(|(name, _)| *name == "function")?;
        Some(at(
            1064,
            offset,
            "this function has no \"{\" before its body",
        ))
    }

    fn loop_without_do(&self) -> Option<(i64, usize)> {
        let (_, start) = self.parsed_construct()?;
        if self.note(1057).is_some() {
            return Some((1057, start));
        }
        let (_, offset) = self.note(1058)?;
        self.text[start..offset]
            .contains('\n')
            .then_some((1058, start))
    }

    fn case_without_esac(&self) -> Option<(usize, i64)> {
        let (_, start) = [self.parsed_construct(), self.enclosing_construct()]
            .into_iter()
            .flatten()
            .find(|(name, _)| *name == "case expression")?;
        let closes = without_quoted_text_and_comments(self.rest(start))
            .split(ends_a_word)
            .any(|word| word == "esac");
        (!closes).then_some((start, PARSED_CONSTRUCT))
    }

    fn opening_without_a_command(&self) -> Option<(i64, Range<usize>)> {
        [1048, 1055, 1060].into_iter().find_map(|code| {
            let (_, offset) = self.note(code)?;
            if self.rest(offset).starts_with("do") && code == 1060 {
                return Some((code, offset..offset + "do".len()));
            }
            let opening = self.text[..offset].trim_end();
            let word_start = opening
                .rfind(|character: char| character.is_whitespace() || character == ';')
                .map_or(0, |index| index + 1);
            Some((code, word_start..opening.len()))
        })
    }

    fn problem_in_the_words_of_shellcheck(&self) -> Option<ShellSyntaxError> {
        let note = self.notes.iter().find(|note| {
            note.severity == Severity::ErrorC
                && ![PARSED_CONSTRUCT, PARSE_FAILURE, 1056, 1058].contains(&note.code)
                && !SECOND_HALVES.contains(&note.code)
        })?;
        let offset = byte_offset_of(self.text, &note.start)?;
        let message = note.message.strip_suffix('.').unwrap_or(&note.message);
        let place = if self
            .rest(offset)
            .starts_with(|next: char| !next.is_whitespace())
        {
            self.token_range(offset)
        } else {
            self.last_character_before(offset)
        };
        Some(ShellSyntaxError::new(note.code, place, message))
    }

    fn last_character_before(&self, offset: usize) -> Range<usize> {
        let before = self.text[..offset].trim_end();
        let last = before.chars().next_back().map_or(0, char::len_utf8);
        before.len() - last..before.len()
    }

    fn unclosed_delimiter(&self) -> Option<ShellSyntaxError> {
        let (construct, start) = self.parsed_construct()?;
        let (failure, stop) = self.note(PARSE_FAILURE)?;
        let start = self
            .note(1078)
            .filter(|_| construct == "double quoted string")
            .map_or(start, |(_, first_suspect)| first_suspect);
        let rest = self.rest(start);
        if construct == "test expression" {
            let opening = if rest.starts_with("[[") { "[[" } else { "[" };
            if test_expression_has_its_closing(rest, opening) {
                return None;
            }
            let statement = format!(
                "this \"{opening}\" has no closing \"{}\"",
                opening.replace('[', "]")
            );
            return Some(ShellSyntaxError::new(
                PARSED_CONSTRUCT,
                start..start + opening.len(),
                if opening == "[[" {
                    self.shell_stops_here(&statement)
                } else {
                    format!("{statement}, so the test always fails")
                },
            ));
        }
        let lacks_the_double_parenthesis = failure.message.starts_with("Expected a double ))");
        if !lacks_the_double_parenthesis && !self.rest(stop).trim().is_empty() {
            return None;
        }
        let (opening, closing) = DELIMITERS
            .iter()
            .find(|(opening, _)| rest.starts_with(opening))?;
        let statement = match *opening {
            "\"" => "this double quote is never closed".to_owned(),
            "'" => "this single quote is never closed".to_owned(),
            "`" => "this backtick is never closed".to_owned(),
            _ => format!("this \"{opening}\" has no closing \"{closing}\""),
        };
        let error = ShellSyntaxError::new(
            PARSED_CONSTRUCT,
            start..start + opening.len(),
            self.shell_stops_here(&statement),
        );
        Some(match *opening {
            "'" if self.is_an_apostrophe(start) => {
                error.with_help("put the text in double quotes to write an apostrophe")
            }
            "{" if without_quoted_text_and_comments(rest).contains('}') => {
                error.with_help("a \"}\" ends the group only after a \";\" or a new line")
            }
            _ => error,
        })
    }

    fn is_an_apostrophe(&self, offset: usize) -> bool {
        self.text[..offset].ends_with(char::is_alphabetic)
            && self.rest(offset + 1).starts_with(char::is_alphabetic)
    }

    fn missing_operand(&self) -> Option<ShellSyntaxError> {
        let (failure, stop) = self.note(PARSE_FAILURE)?;
        if let Some(("redirection", start)) = self.parsed_construct() {
            let operator = first_token(self.rest(start));
            return Some(ShellSyntaxError::new(
                PARSED_CONSTRUCT,
                start..start + operator.len(),
                self.shell_stops_here(&format!("\"{operator}\" has no file name after it")),
            ));
        }
        if !failure.message.starts_with("Expected a command") {
            return None;
        }
        let before = self.text[..stop].trim_end();
        let operator = ["&&", "||", "|&", "|", "!"]
            .into_iter()
            .find(|operator| before.ends_with(operator))?;
        Some(ShellSyntaxError::new(
            PARSE_FAILURE,
            before.len() - operator.len()..before.len(),
            self.shell_stops_here(&format!("\"{operator}\" has no command after it")),
        ))
    }

    fn unexpected_text(&self) -> Option<ShellSyntaxError> {
        let (_, stop) = self.note(PARSE_FAILURE)?;
        let construct = self.parsed_construct();
        if construct.is_some_and(|(name, _)| name == "test expression") {
            return None;
        }
        let name = construct.map_or("script", |(name, _)| name_of_construct(name));
        let token = first_token(self.rest(stop));
        if let Some((keyword, opening)) = CLOSING_KEYWORDS
            .into_iter()
            .filter(|keyword| self.text[..stop].ends_with(keyword))
            .find_map(|keyword| Some((keyword, opening_of(keyword)?)))
        {
            return Some(ShellSyntaxError::new(
                PARSE_FAILURE,
                stop - keyword.len()..stop,
                self.shell_stops_here(&format!("this \"{keyword}\" has no {opening} before it")),
            ));
        }
        let is_a_masked_template = token.chars().all(|character| character == '_');
        if is_a_masked_template || ["\n", ")", "`"].contains(&token) {
            let start = construct.map_or(stop, |(_, start)| start);
            return Some(ShellSyntaxError::new(
                PARSED_CONSTRUCT,
                self.token_range(start),
                self.shell_stops_here(&format!("this {name} isn't complete")),
            ));
        }
        Some(ShellSyntaxError::new(
            PARSE_FAILURE,
            stop..stop + token.len(),
            self.shell_stops_here(&format!("\"{token}\" isn't valid in this {name}")),
        ))
    }
}

const DELIMITERS: [(&str, &str); 14] = [
    ("$((", "))"),
    ("((", "))"),
    ("$(", ")"),
    ("${", "}"),
    ("$[", "]"),
    ("<(", ")"),
    (">(", ")"),
    ("=(", ")"),
    ("$'", "'"),
    ("(", ")"),
    ("{", "}"),
    ("\"", "\""),
    ("'", "'"),
    ("`", "`"),
];

/// Bash reads some test expressions that ShellCheck can't, such as `[ "$a" $operator "$b" ]`.
fn test_expression_has_its_closing(test: &str, opening: &str) -> bool {
    let after_the_opening = &test[opening.len()..];
    if opening == "[" {
        return without_quoted_text_and_comments(&with_quoted_brackets_unquoted(after_the_opening))
            .lines()
            .next()
            .is_some_and(|line| line.split(ends_a_word).any(|word| word == "]"));
    }
    without_quoted_text_and_comments(after_the_opening)
        .split(ends_a_word)
        .take_while(|word| !["[[", "then", "do"].contains(word))
        .any(|word| word == "]]")
}

/// `[` is a command, so its last argument `]` may stand in quotes.
fn with_quoted_brackets_unquoted(test: &str) -> String {
    ["']'", "\"]\"", "\\]"]
        .into_iter()
        .fold(test.to_owned(), |test, quoted| test.replace(quoted, "]"))
}

fn ends_a_word(character: char) -> bool {
    character.is_whitespace() || ";&|()".contains(character)
}

/// The script with `_` for each quoted or escaped text, a space for each line continuation and
/// no comments.
fn without_quoted_text_and_comments(script: &str) -> String {
    let mut code = String::new();
    let mut open_quote = None;
    let mut characters = script.chars();
    while let Some(character) = characters.next() {
        match (open_quote, character) {
            (Some(quote), _) if character == quote => open_quote = None,
            (Some('"') | None, '\\') => {
                let escaped = characters.next();
                if open_quote.is_none() {
                    code.push(if escaped == Some('\n') { ' ' } else { '_' });
                }
            }
            (None, '"' | '\'') => {
                open_quote = Some(character);
                code.push('_');
            }
            (None, '#') if code.chars().next_back().is_none_or(ends_a_word) => {
                if characters.by_ref().any(|skipped| skipped == '\n') {
                    code.push('\n');
                }
            }
            (None, _) => code.push(character),
            (Some(_), _) => {}
        }
    }
    code
}

const CLOSING_KEYWORDS: [&str; 7] = ["then", "elif", "else", "fi", "done", "do", "esac"];

fn opening_of(token: &str) -> Option<&'static str> {
    match token {
        "then" | "elif" | "else" | "fi" => Some("\"if\""),
        "do" | "done" => Some("\"for\", \"while\" or \"until\""),
        "esac" => Some("\"case\""),
        "}" => Some("\"{\""),
        ")" => Some("\"(\""),
        _ => None,
    }
}

fn name_of_construct(name: &str) -> &str {
    match name {
        "command expansion" => "command substitution",
        "backtick expansion" => "backtick command",
        "if expression" => "\"if\"",
        "then clause" => "\"then\"",
        "elif clause" => "\"elif\"",
        "else clause" => "\"else\"",
        "case expression" | "case item" => "\"case\"",
        "for loop" => "\"for\"",
        "select loop" => "\"select\"",
        "while loop" => "\"while\"",
        "until loop" => "\"until\"",
        "simple command" => "command",
        "explicit subshell" => "subshell",
        other => other,
    }
}

/// The operator or the word that `text` starts with.
fn first_token(text: &str) -> &str {
    const OPERATORS: [&str; 21] = [
        "&>>", "<<<", "<<-", ";;&", "&&", "||", "|&", ";;", ";&", "&>", ">>", "<<", ">&", "<&",
        ">|", "<>", "((", "<", ">", "|", "&",
    ];
    if let Some(operator) = OPERATORS
        .into_iter()
        .find(|operator| text.starts_with(operator))
    {
        return operator;
    }
    let is_one_character = |character: char| "(){}[];'\"`\n".contains(character);
    if let Some(first) = text.chars().next().filter(|first| is_one_character(*first)) {
        return &text[..first.len_utf8()];
    }
    let end = text
        .find(|character: char| {
            character.is_whitespace() || "&|<>".contains(character) || is_one_character(character)
        })
        .unwrap_or(text.len());
    &text[..end]
}

/// The word after `<<` without its quotes, as Bash compares it with each line.
fn here_document_end_token(here_document: &str) -> Option<String> {
    let after_the_operator = here_document
        .strip_prefix("<<-")
        .or_else(|| here_document.strip_prefix("<<"))?;
    let word = after_the_operator.trim_start_matches([' ', '\t']);
    let mut end_token = String::new();
    let mut open_quote = None;
    let mut characters = word.chars().peekable();
    while let Some(character) = characters.next() {
        match (open_quote, character) {
            (Some(quote), _) if character == quote => open_quote = None,
            (Some('"'), '\\') => {
                end_token.extend(
                    characters
                        .next_if(|next| "\"\\$`".contains(*next))
                        .or(Some(character)),
                );
            }
            (None, '\\') => end_token.extend(characters.next()),
            (None, '"' | '\'') => open_quote = Some(character),
            (None, _) if character.is_whitespace() || ";&|<>()".contains(character) => break,
            _ => end_token.push(character),
        }
    }
    (open_quote.is_none() && !end_token.is_empty()).then_some(end_token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_script_parsing::parsed_shell_script;

    /// Scripts apart by a line `---`. A script line starts with two spaces, and a line that starts
    /// with `>` describes the error in the line above it.
    const SCRIPTS_WITH_THEIR_ERRORS: &str =
        include_str!("testdata/scripts_with_their_syntax_errors.txt");

    fn syntax_error_in(script: &str, shell: Shell) -> Option<ShellSyntaxError> {
        parsed_shell_script(script, shell)
            .err()
            .and_then(|failure| failure.syntax_error)
    }

    fn description_of(error: &ShellSyntaxError, line_start: usize) -> String {
        let severity = if error.severity == Severity::ErrorC {
            "error"
        } else {
            "warning"
        };
        let mut description = format!(
            "> {}{} {severity}: {}\n",
            " ".repeat(error.byte_range.start - line_start),
            "^".repeat(error.byte_range.len()),
            error.statement
        );
        if let Some(help) = &error.help {
            description.push_str(&format!("> help: {help}\n"));
        }
        description
    }

    fn with_its_error(script: &str) -> String {
        let error = syntax_error_in(script, Shell::Bash);
        let mut shown = String::new();
        let mut line_start = 0;
        for line in script.split_inclusive('\n') {
            shown.push_str("  ");
            shown.push_str(line);
            let line_end = line_start + line.len();
            if let Some(error) = &error
                && (line_start..line_end).contains(&error.byte_range.start)
            {
                shown.push_str(&description_of(error, line_start));
            }
            line_start = line_end;
        }
        if error.is_none() {
            shown.push_str("> no error\n");
        }
        shown
    }

    #[test]
    fn a_syntax_error_names_the_opening_or_the_token_that_breaks_the_script() {
        let actual: Vec<String> = SCRIPTS_WITH_THEIR_ERRORS
            .split("---\n")
            .map(|described_script| {
                let script: String = described_script
                    .split_inclusive('\n')
                    .filter_map(|line| line.strip_prefix("  "))
                    .collect();
                with_its_error(&script)
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: actual.join("---\n"),
            expected: SCRIPTS_WITH_THEIR_ERRORS
        );
    }

    #[test]
    fn a_script_for_sh_names_sh() {
        similar_asserts::assert_eq!(
            actual: syntax_error_in("echo a; fi", Shell::Sh).map(|error| error.statement),
            expected: Some("this \"fi\" has no \"if\" before it, sh stops here".to_owned())
        );
    }
}
