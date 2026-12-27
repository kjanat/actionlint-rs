use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_actions_expressions::syntax::scan_template_expressions;
use actionlint_diagnostics::source_text::positions_between;
use actionlint_project_model::step_shells::ShellDialect;
use shuck_ast::Assignment;
use shuck_ast::AssignmentValue;
use shuck_ast::BourneParameterExpansion;
use shuck_ast::Command;
use shuck_ast::CompoundCommand;
use shuck_ast::ConditionalExpr;
use shuck_ast::DeclOperand;
use shuck_ast::Heredoc;
use shuck_ast::NormalizedDeclaration;
use shuck_ast::ParameterExpansionSyntax;
use shuck_ast::RedirectTarget;
use shuck_ast::Span;
use shuck_ast::Stmt;
use shuck_ast::Word;
use shuck_ast::WordPart;
use shuck_ast::WordPartNode;
use shuck_ast::normalize_command;
use shuck_ast::static_word_text;
use shuck_indexer::Indexer;
use shuck_parser::parser::ParseResult;
use shuck_parser::parser::ParseStatus;
use shuck_parser::parser::Parser;
use shuck_semantic::BindingKind;
use shuck_semantic::CommandId;
use shuck_semantic::FlowContext;
use shuck_semantic::ScopeId;
use shuck_semantic::SemanticBuildOptions;
use shuck_semantic::TraversalObserver;
use shuck_semantic::build_with_observer_with_options;

use crate::scripts::shell_commands::InputOfAStatement;
use crate::scripts::shell_commands::ShellCommand;
use crate::scripts::shell_commands::inputs_of_a_statement;
use crate::scripts::shell_commands::shell_command_of;
use crate::scripts::shell_variable_name::ShellVariableName;
use crate::scripts::template_places::DataArgumentWord;
use crate::scripts::template_places::data_argument_words;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShellVariablePlaceKind {
    Assignment,
    /// A word that holds the name without `$`, such as an operand of `unset`, `printenv` or
    /// `[[ -v ]]`, or a name written with quotes or a line continuation inside it.
    NameInAnotherForm,
    Read,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellVariablePlace {
    pub name: String,
    pub byte_range: Range<usize>,
    pub kind: ShellVariablePlaceKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputedNameUse {
    IndirectExpansion,
    /// `${!PREFIX*}` and `${!PREFIX@}` list the names that start with the prefix.
    NamesWithPrefix(String),
    /// `eval` and a shell that runs command text of this script read names in text that the
    /// parse sees as data.
    EvaluatedCode(String),
    CommandReadingVariablesByName(String),
    /// `declare -p`, `export` without a name and `set` without arguments print variables with
    /// their names.
    VariableListing(String),
    UnsetOfAComputedName,
    AssignmentToAComputedName(String),
}

impl ComputedNameUse {
    pub fn can_name(&self, name: &str) -> bool {
        match self {
            Self::NamesWithPrefix(prefix) => name.starts_with(prefix.as_str()),
            Self::IndirectExpansion
            | Self::EvaluatedCode(_)
            | Self::CommandReadingVariablesByName(_)
            | Self::VariableListing(_)
            | Self::UnsetOfAComputedName
            | Self::AssignmentToAComputedName(_) => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputedNameUseInScript {
    pub computed_name_use: ComputedNameUse,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunScriptVariables {
    pub places: Vec<ShellVariablePlace>,
    pub computed_name_uses: Vec<ComputedNameUseInScript>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunScriptReadingFailure {
    ShellSyntaxError {
        byte_range: Range<usize>,
        message: String,
    },
    /// The opening brace that leaves more than [`UNCLOSED_OPENING_BRACE_LIMIT`] braces unclosed.
    UnclosedOpeningBracesPastTheLimit { byte_range: Range<usize> },
}

impl RunScriptReadingFailure {
    pub fn byte_range(&self) -> &Range<usize> {
        match self {
            Self::ShellSyntaxError { byte_range, .. }
            | Self::UnclosedOpeningBracesPastTheLimit { byte_range } => byte_range,
        }
    }
}

/// shuck-parser 0.2.13 takes time quadratic in the opening braces of one word: 2000 take about
/// 13 ms in a release build, and 16000 take about 0.8 s.
pub const UNCLOSED_OPENING_BRACE_LIMIT: usize = 2000;

/// `printenv` and `env` without operands print every variable, `printenv NAME` prints the
/// variable it names, and `envsubst` replaces each `$NAME` in its input.
///
/// - `printenv`, `env`: [GNU Coreutils, printenv][printenv], [env][env]
/// - `envsubst`: [GNU gettext, envsubst][envsubst]
/// - `compgen -v`: [Bash Reference Manual, Programmable Completion Builtins][compgen]
///
/// [printenv]: https://www.gnu.org/software/coreutils/manual/html_node/printenv-invocation.html
/// [env]: https://www.gnu.org/software/coreutils/manual/html_node/env-invocation.html
/// [envsubst]: https://www.gnu.org/software/gettext/manual/html_node/envsubst-Invocation.html
/// [compgen]: https://www.gnu.org/software/bash/manual/html_node/Programmable-Completion-Builtins.html
const COMMANDS_LISTING_VARIABLES_WITHOUT_OPERANDS: [&str; 2] = ["printenv", "env"];

/// The Bash builtins outside the declaration builtins that assign the variables their operands
/// name, with the options of each that take an argument.
///
/// - [Bash Reference Manual, Bash Builtin Commands][builtins]
///
/// [builtins]: https://www.gnu.org/software/bash/manual/html_node/Bash-Builtins.html
const COMMANDS_ASSIGNING_NAMED_VARIABLES: [(&str, &str); 5] = [
    ("read", "adinNptu"),
    ("getopts", ""),
    ("mapfile", "dnOsuCc"),
    ("readarray", "dnOsuCc"),
    ("printf", "v"),
];

/// A shell runs the command string after `-c`, and a shell with `-s` or without a script file
/// operand reads its commands from the standard input, such as a here-document of this script.
///
/// - [Bash Reference Manual, Invoking Bash][invoking]
///
/// [invoking]: https://www.gnu.org/software/bash/manual/html_node/Invoking-Bash.html
const SHELLS_RUNNING_COMMAND_TEXT: [&str; 6] = ["bash", "sh", "zsh", "dash", "ksh", "mksh"];

/// `source` and `.` run the commands of the file they name, and `/dev/stdin` gives them the
/// standard input, such as a here-document of this script.
///
/// - [Bash Reference Manual, Bourne Shell Builtins][builtins]
///
/// [builtins]: https://www.gnu.org/software/bash/manual/html_node/Bourne-Shell-Builtins.html
const FILES_OF_THE_STANDARD_INPUT: [&str; 3] = ["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"];

pub(crate) struct CommandRunningItsOperand {
    pub(crate) name: &'static str,
    options_with_an_argument: &'static [&'static str],
    operands_before_the_command: usize,
    pub(crate) assignments_before_the_command: bool,
}

/// - `env`, `nohup`, `timeout`, `nice`, `stdbuf`: [GNU Coreutils][coreutils]
/// - `xargs`: [GNU Findutils, Invoking xargs][xargs]
///
/// [coreutils]: https://www.gnu.org/software/coreutils/manual/html_node/Modified-command-invocation.html
/// [xargs]: https://www.gnu.org/software/findutils/manual/html_node/find_html/Invoking-xargs.html
pub(crate) const COMMANDS_RUNNING_THEIR_OPERAND: [CommandRunningItsOperand; 6] = [
    CommandRunningItsOperand {
        name: "env",
        options_with_an_argument: &["-u", "--unset", "-C", "--chdir", "-S", "--split-string"],
        operands_before_the_command: 0,
        assignments_before_the_command: true,
    },
    CommandRunningItsOperand {
        name: "nohup",
        options_with_an_argument: &[],
        operands_before_the_command: 0,
        assignments_before_the_command: false,
    },
    CommandRunningItsOperand {
        name: "timeout",
        options_with_an_argument: &["-s", "--signal", "-k", "--kill-after"],
        operands_before_the_command: 1,
        assignments_before_the_command: false,
    },
    CommandRunningItsOperand {
        name: "nice",
        options_with_an_argument: &["-n", "--adjustment"],
        operands_before_the_command: 0,
        assignments_before_the_command: false,
    },
    CommandRunningItsOperand {
        name: "xargs",
        options_with_an_argument: &[
            "-a",
            "--arg-file",
            "-d",
            "--delimiter",
            "-E",
            "-I",
            "-L",
            "--max-lines",
            "-n",
            "--max-args",
            "-P",
            "--max-procs",
            "-s",
            "--max-chars",
        ],
        operands_before_the_command: 0,
        assignments_before_the_command: false,
    },
    CommandRunningItsOperand {
        name: "stdbuf",
        options_with_an_argument: &["-i", "-o", "-e", "--input", "--output", "--error"],
        operands_before_the_command: 0,
        assignments_before_the_command: false,
    },
];

pub(crate) const TEMPLATE_BYTE_STAND_IN: u8 = b'.';

const LINE_CONTINUATION: &str = "\\\n";

/// A bash or sh run script parsed once, with the variables it reads and sets and the names of
/// the functions it declares and the commands it runs.
pub(crate) struct ParsedShellScript {
    pub(crate) source: String,
    pub(crate) template_ranges: Vec<Range<usize>>,
    pub(crate) parsed: ParseResult,
    pub(crate) variables: RunScriptVariables,
    pub(crate) function_names: BTreeSet<String>,
    pub(crate) data_arguments: Vec<DataArgumentWord>,
    pub(crate) commands: Vec<ShellCommand>,
    pub(crate) statement_inputs: Vec<InputOfAStatement>,
}

pub fn read_run_script_variables(
    script: &str,
    dialect: ShellDialect,
) -> Result<RunScriptVariables, RunScriptReadingFailure> {
    parse_shell_script(script, dialect).map(|parsed| parsed.variables)
}

pub(crate) fn parse_shell_script(
    script: &str,
    dialect: ShellDialect,
) -> Result<ParsedShellScript, RunScriptReadingFailure> {
    let template_ranges = template_ranges(script);
    let source = script_with_templates_masked(script, &template_ranges, TEMPLATE_BYTE_STAND_IN);
    if let Some(byte_range) = opening_brace_past_the_limit(&source) {
        return Err(RunScriptReadingFailure::UnclosedOpeningBracesPastTheLimit { byte_range });
    }
    parse_masked_script(
        source,
        template_ranges,
        dialect,
        DelimiterContinuations::JoinOnce,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelimiterContinuations {
    JoinOnce,
    AlreadyJoined,
}

fn parse_masked_script(
    source: String,
    template_ranges: Vec<Range<usize>>,
    dialect: ShellDialect,
    delimiter_continuations: DelimiterContinuations,
) -> Result<ParsedShellScript, RunScriptReadingFailure> {
    let parser_dialect = match dialect {
        ShellDialect::Bash => shuck_parser::parser::ShellDialect::Bash,
        ShellDialect::Sh => shuck_parser::parser::ShellDialect::Posix,
    };
    let parsed = Parser::with_dialect(&source, parser_dialect).parse();
    if parsed.status != ParseStatus::Clean {
        let (byte_range, message) = parsed.diagnostics.first().map_or_else(
            || {
                (
                    0..source.len(),
                    "the shell parser rejects the script".to_owned(),
                )
            },
            |diagnostic| (byte_range(diagnostic.span), diagnostic.message.clone()),
        );
        return Err(RunScriptReadingFailure::ShellSyntaxError {
            byte_range,
            message,
        });
    }
    let indexer = Indexer::new(&source, &parsed);
    let mut commands = CommandReader {
        source: &source,
        found: RunScriptVariables::default(),
        here_documents_without_their_closing_line: Vec::new(),
        data_arguments: Vec::new(),
        commands: Vec::new(),
        statement_inputs: Vec::new(),
    };
    let model = build_with_observer_with_options(
        &parsed.file,
        &source,
        &indexer,
        &mut commands,
        SemanticBuildOptions::default(),
    );
    let unclosed = commands.here_documents_without_their_closing_line;
    let data_arguments = commands.data_arguments;
    let commands_of_the_script = commands.commands;
    let statement_inputs = commands.statement_inputs;
    if delimiter_continuations == DelimiterContinuations::JoinOnce
        && let Some(joined) = source_with_delimiter_continuations_joined(&source, &unclosed)
    {
        return parse_masked_script(
            joined,
            template_ranges,
            dialect,
            DelimiterContinuations::AlreadyJoined,
        );
    }
    if let Some(here_document) = unclosed.first() {
        return Err(RunScriptReadingFailure::ShellSyntaxError {
            byte_range: here_document.body_range.clone(),
            message: format!(
                "the here-document has no line \"{}\" that closes it",
                here_document.delimiter
            ),
        });
    }
    let mut found = commands.found;
    let mut function_names = BTreeSet::new();
    for reference in model.references() {
        let name_range = byte_range(reference.name_span);
        let (name, name_range) =
            name_joined_across_line_continuations(&source, reference.name.as_str(), name_range);
        if !is_a_variable_name(&name) {
            continue;
        }
        let kind = if source.get(name_range.clone()) == Some(name.as_str()) {
            ShellVariablePlaceKind::Read
        } else {
            ShellVariablePlaceKind::NameInAnotherForm
        };
        found.places.push(ShellVariablePlace {
            name,
            byte_range: name_range,
            kind,
        });
    }
    for binding in model.bindings() {
        if binding.kind == BindingKind::FunctionDefinition {
            function_names.insert(binding.name.as_str().to_owned());
            continue;
        }
        found.places.push(ShellVariablePlace {
            name: binding.name.as_str().to_owned(),
            byte_range: byte_range(binding.span),
            kind: ShellVariablePlaceKind::Assignment,
        });
    }
    found
        .places
        .sort_by_key(|place| (place.byte_range.start, place.byte_range.end, place.kind));
    found.places.dedup_by(|later, earlier| {
        later.name == earlier.name && later.byte_range == earlier.byte_range
    });
    found
        .computed_name_uses
        .sort_by_key(|computed| (computed.byte_range.start, computed.byte_range.end));
    Ok(ParsedShellScript {
        source,
        template_ranges,
        parsed,
        variables: found,
        function_names,
        data_arguments,
        commands: commands_of_the_script,
        statement_inputs,
    })
}

pub(crate) fn template_ranges(script: &str) -> Vec<Range<usize>> {
    let scan = scan_template_expressions(script);
    let mut ranges: Vec<Range<usize>> = scan
        .terminated_expressions
        .iter()
        .map(|location| {
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize()
        })
        .collect();
    if let Some(unterminated) = scan.unterminated_expression {
        ranges.push(unterminated.opening_delimiter_span.start().to_usize()..script.len());
    }
    ranges
}

/// The templates that share a byte with `range`. The ranges stand in the order of the script.
pub(crate) fn templates_in_range<'ranges>(
    template_ranges: &'ranges [Range<usize>],
    range: &Range<usize>,
) -> &'ranges [Range<usize>] {
    &template_ranges[positions_between(
        template_ranges,
        |template| template.end <= range.start,
        |template| template.start >= range.end,
    )]
}

pub(crate) fn script_with_templates_masked(
    script: &str,
    template_ranges: &[Range<usize>],
    stand_in: u8,
) -> String {
    let mut bytes = script.as_bytes().to_vec();
    for range in template_ranges {
        if let Some(template) = bytes.get_mut(range.clone()) {
            template.fill(stand_in);
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| script.to_owned())
}

/// Bash removes a backslash before a line break before it reads a name, and shuck-parser 0.2.13
/// ends a `$name` expansion at that backslash.
///
/// - [Bash Reference Manual, Escape Character][escape]
///
/// [escape]: https://www.gnu.org/software/bash/manual/html_node/Escape-Character.html
fn name_joined_across_line_continuations(
    source: &str,
    name: &str,
    name_range: Range<usize>,
) -> (String, Range<usize>) {
    let mut joined = name.to_owned();
    let mut end = name_range.end;
    while let Some(continued) = source
        .get(end..)
        .and_then(|rest| rest.strip_prefix(LINE_CONTINUATION))
    {
        let part_length = continued
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        if part_length == 0 {
            break;
        }
        joined.push_str(&continued[..part_length]);
        end += LINE_CONTINUATION.len() + part_length;
    }
    (joined, name_range.start..end)
}

pub(crate) fn byte_range(span: Span) -> Range<usize> {
    span.start.offset()..span.end.offset()
}

fn declaration_range(declaration: &NormalizedDeclaration<'_>) -> Range<usize> {
    let end =
        declaration
            .operands
            .last()
            .map_or(declaration.head_span.end, |operand| match operand {
                DeclOperand::Flag(word) | DeclOperand::Dynamic(word) => word.span.end,
                DeclOperand::Name(reference) => reference.span.end,
                DeclOperand::Assignment(assignment) => assignment.span.end,
            });
    declaration.head_span.start.offset()..end.offset()
}

/// Another program can read a variable whose name stands in its arguments, such as
/// `jq -n '$ENV.NAME'`.
fn names_in_text_outside_expansions(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    let mut previous = None;
    while let Some(start) =
        rest.find(|character: char| character == '_' || character.is_ascii_alphanumeric())
    {
        let length = rest[start..]
            .find(|character: char| character != '_' && !character.is_ascii_alphanumeric())
            .unwrap_or(rest.len() - start);
        let before = rest[..start].chars().next_back().or(previous);
        let name = &rest[start..start + length];
        let follows_a_dollar_sign = matches!(before, Some('$' | '{'));
        if !follows_a_dollar_sign && is_a_variable_name(name) {
            names.push(name);
        }
        previous = name.chars().next_back();
        rest = &rest[start + length..];
    }
    names
}

/// The line after the body of a here-document holds its delimiter, after the tabs that `<<-`
/// removes. shuck-parser 0.2.13 runs a body to the end of the script when it reads the
/// delimiter wrong, such as `<<$'\x45OF'`.
fn here_document_closes(source: &str, here_document: &Heredoc) -> bool {
    let Some(rest) = source.get(here_document.body.span.end.offset()..) else {
        return false;
    };
    let line = rest.split('\n').next().unwrap_or_default();
    let line = if here_document.delimiter.strip_tabs {
        line.trim_start_matches('\t')
    } else {
        line
    };
    line == here_document.delimiter.cooked.as_str()
}

fn opening_brace_past_the_limit(source: &str) -> Option<Range<usize>> {
    let mut unclosed = 0_usize;
    for (offset, byte) in source.bytes().enumerate() {
        match byte {
            b'{' if unclosed == UNCLOSED_OPENING_BRACE_LIMIT => return Some(offset..offset + 1),
            b'{' => unclosed += 1,
            b'}' => unclosed = unclosed.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// Bash removes a backslash before a line break inside an unquoted here-document delimiter, so
/// `<<EO\`, a line break and `F` end at `EOF`. shuck-parser 0.2.13 keeps the line break in the
/// delimiter. The joined source moves the rest of the delimiter over the continuation and pads the
/// line with blanks, so every byte after the delimiter keeps its offset.
///
/// - [Bash Reference Manual, Here Documents][here-documents]
///
/// [here-documents]: https://www.gnu.org/software/bash/manual/html_node/Redirections.html#Here-Documents
fn source_with_delimiter_continuations_joined(
    source: &str,
    unclosed: &[HereDocumentWithoutItsClosingLine],
) -> Option<String> {
    let mut joined = source.to_owned();
    let mut changed = false;
    for here_document in unclosed {
        let Some(delimiter) = source.get(here_document.delimiter_range.clone()) else {
            continue;
        };
        let without_continuations = delimiter.replace(LINE_CONTINUATION, "");
        let quoted = without_continuations.contains(['\'', '"', '\\', '$', '`']);
        if quoted || without_continuations.len() == delimiter.len() {
            continue;
        }
        let padding = " ".repeat(delimiter.len() - without_continuations.len());
        joined.replace_range(
            here_document.delimiter_range.clone(),
            &format!("{without_continuations}{padding}"),
        );
        changed = true;
    }
    changed.then_some(joined)
}

fn command_basename(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn holds_a_process_substitution(word: &Word) -> bool {
    word.parts
        .iter()
        .any(|part| matches!(part.kind, WordPart::ProcessSubstitution { .. }))
}

pub(crate) fn runs_a_shell_on_command_text(source: &str, name: &str, arguments: &[&Word]) -> bool {
    let name = command_basename(name);
    if name == "source" || name == "." {
        return arguments.first().is_some_and(|file| {
            static_word_text(file, source)
                .is_some_and(|text| FILES_OF_THE_STANDARD_INPUT.contains(&text.as_ref()))
                || holds_a_process_substitution(file)
        });
    }
    if let Some(wrapper) = COMMANDS_RUNNING_THEIR_OPERAND
        .iter()
        .find(|wrapper| wrapper.name == name)
    {
        return command_operand(source, wrapper, arguments).is_some_and(
            |(command, command_arguments)| {
                runs_a_shell_on_command_text(source, &command, command_arguments)
            },
        );
    }
    if !SHELLS_RUNNING_COMMAND_TEXT.contains(&name) {
        return false;
    }
    let mut skips_the_next_word = false;
    for word in arguments {
        if std::mem::take(&mut skips_the_next_word) {
            continue;
        }
        let Some(text) = static_word_text(word, source) else {
            return false;
        };
        if matches!(text.as_ref(), "-o" | "+o" | "-O" | "+O") {
            skips_the_next_word = true;
            continue;
        }
        if !(text.starts_with('-') || text.starts_with('+')) {
            return false;
        }
        let short_options = text
            .strip_prefix('-')
            .filter(|flags| !flags.starts_with('-'));
        if short_options.is_some_and(|flags| flags.contains('c') || flags.contains('s')) {
            return true;
        }
    }
    true
}

pub(crate) fn command_operand<'word>(
    source: &str,
    wrapper: &CommandRunningItsOperand,
    arguments: &'word [&'word Word],
) -> Option<(String, &'word [&'word Word])> {
    let mut operands_to_skip = wrapper.operands_before_the_command;
    let mut options_end = false;
    let mut index = 0;
    while let Some(word) = arguments.get(index) {
        index += 1;
        let Some(text) = static_word_text(word, source) else {
            let assigns_a_variable = wrapper.assignments_before_the_command
                && source.get(byte_range(word.span)).is_some_and(|written| {
                    let name = written.split(['$', '`']).next().unwrap_or_default();
                    name.contains('=')
                });
            if assigns_a_variable {
                options_end = true;
                continue;
            }
            return None;
        };
        if !options_end && text == "--" {
            options_end = true;
            continue;
        }
        if !options_end && text.len() > 1 && text.starts_with('-') {
            if wrapper.options_with_an_argument.contains(&text.as_ref()) {
                index += 1;
            }
            continue;
        }
        options_end = true;
        if wrapper.assignments_before_the_command && text.contains('=') {
            continue;
        }
        if operands_to_skip > 0 {
            operands_to_skip -= 1;
            continue;
        }
        return Some((
            text.into_owned(),
            arguments.get(index..).unwrap_or_default(),
        ));
    }
    None
}

/// `declare -p`, and a declaration builtin without a name, print variables with their names.
///
/// - [Bash Reference Manual, Bash Builtin Commands][builtins]
///
/// [builtins]: https://www.gnu.org/software/bash/manual/html_node/Bash-Builtins.html
pub(crate) fn declaration_lists_variables(source: &str, operands: &[DeclOperand]) -> bool {
    let mut lists_variables = false;
    let mut names_a_variable = false;
    for operand in operands {
        let word = match operand {
            DeclOperand::Flag(word) | DeclOperand::Dynamic(word) => word,
            DeclOperand::Name(_) | DeclOperand::Assignment(_) => {
                names_a_variable = true;
                continue;
            }
        };
        match static_word_text(word, source).as_deref() {
            Some(option) if option.starts_with('-') || option.starts_with('+') => {
                lists_variables |= option.starts_with('-') && option.contains('p');
            }
            Some(_) | None => names_a_variable = true,
        }
    }
    lists_variables || !names_a_variable
}

fn name_before_subscript(text: &str) -> &str {
    text.split_once('[').map_or(text, |(name, _)| name)
}

fn is_a_variable_name(text: &str) -> bool {
    ShellVariableName::parse(name_before_subscript(text)).is_ok()
}

struct CommandReader<'source> {
    source: &'source str,
    found: RunScriptVariables,
    here_documents_without_their_closing_line: Vec<HereDocumentWithoutItsClosingLine>,
    data_arguments: Vec<DataArgumentWord>,
    commands: Vec<ShellCommand>,
    statement_inputs: Vec<InputOfAStatement>,
}

struct HereDocumentWithoutItsClosingLine {
    body_range: Range<usize>,
    delimiter_range: Range<usize>,
    delimiter: String,
}

impl<'a> TraversalObserver<'a> for CommandReader<'_> {
    fn recorded_command(
        &mut self,
        _id: CommandId,
        statement: &'a Stmt,
        _scope: ScopeId,
        _flow: FlowContext,
    ) {
        self.statement_inputs
            .extend(inputs_of_a_statement(statement, self.source));
        for redirect in &statement.redirects {
            if let RedirectTarget::Heredoc(here_document) = &redirect.target
                && !here_document_closes(self.source, here_document)
            {
                self.here_documents_without_their_closing_line.push(
                    HereDocumentWithoutItsClosingLine {
                        body_range: byte_range(here_document.body.span),
                        delimiter_range: byte_range(here_document.delimiter.span),
                        delimiter: here_document.delimiter.cooked.to_string(),
                    },
                );
            }
        }
    }

    fn enter_command(&mut self, command: &Command, _scope: ScopeId, _flow: FlowContext) {
        self.read_words_of(command);
        self.commands.extend(shell_command_of(command, self.source));
        if let Command::Simple(simple) = command {
            self.data_arguments
                .extend(data_argument_words(simple, self.source));
        }
        let normalized = normalize_command(command, self.source);
        let Some(name) = normalized.effective_or_literal_name() else {
            return;
        };
        let command_range = normalized
            .body_words
            .first()
            .zip(normalized.body_words.last())
            .map_or_else(
                || byte_range(normalized.body_span),
                |(first, last)| first.span.start.offset()..last.span.end.offset(),
            );
        let command_word_range = normalized
            .body_word_span()
            .map_or_else(|| command_range.clone(), byte_range);
        let arguments = normalized.body_args();
        for argument in arguments {
            self.read_word_as_a_name(argument);
        }
        let only_options = arguments.iter().all(|word| {
            static_word_text(word, self.source).is_some_and(|text| text.starts_with('-'))
        });
        let names_a_variable_through_an_expansion = arguments
            .iter()
            .any(|word| static_word_text(word, self.source).is_none());
        let program = command_basename(name);
        if program == "eval" || runs_a_shell_on_command_text(self.source, name, arguments) {
            self.computed(
                ComputedNameUse::EvaluatedCode(name.to_owned()),
                command_range,
            );
        } else if program == "envsubst"
            || (program == "printenv" && names_a_variable_through_an_expansion)
        {
            self.computed(
                ComputedNameUse::CommandReadingVariablesByName(name.to_owned()),
                command_range,
            );
        } else if (COMMANDS_LISTING_VARIABLES_WITHOUT_OPERANDS.contains(&name) && only_options)
            || (name == "set" && arguments.is_empty())
            || name == "compgen"
        {
            self.computed(
                ComputedNameUse::VariableListing(name.to_owned()),
                command_range,
            );
        } else if name == "unset" {
            self.read_unset(arguments, command_range);
        } else if let Some((_, options_with_an_argument)) = COMMANDS_ASSIGNING_NAMED_VARIABLES
            .iter()
            .find(|(command, _)| *command == name)
        {
            self.read_named_assignments(
                name,
                options_with_an_argument,
                arguments,
                command_range,
                command_word_range,
            );
        }
        if let Some(declaration) = &normalized.declaration {
            self.read_declaration(name, declaration);
        }
    }
}

impl CommandReader<'_> {
    fn computed(&mut self, computed_name_use: ComputedNameUse, byte_range: Range<usize>) {
        self.found.computed_name_uses.push(ComputedNameUseInScript {
            computed_name_use,
            byte_range,
        });
    }

    fn place(&mut self, name: &str, byte_range: Range<usize>, kind: ShellVariablePlaceKind) {
        self.found.places.push(ShellVariablePlace {
            name: name.to_owned(),
            byte_range,
            kind,
        });
    }

    fn read_word_as_a_name(&mut self, word: &Word) {
        let Some(text) = static_word_text(word, self.source) else {
            return;
        };
        let names_a_path = text.contains('/')
            && !text.contains(|character: char| {
                character.is_whitespace() || matches!(character, '$' | '(' | '"' | '\'')
            });
        if text.starts_with('-') || names_a_path {
            return;
        }
        for name in names_in_text_outside_expansions(&text) {
            self.place(
                name,
                byte_range(word.span),
                ShellVariablePlaceKind::NameInAnotherForm,
            );
        }
    }

    fn read_conditional(&mut self, expression: &ConditionalExpr) {
        if let ConditionalExpr::Binary(binary) = expression {
            self.read_conditional(&binary.left);
            self.read_conditional(&binary.right);
        }
        if let ConditionalExpr::Unary(unary) = expression {
            self.read_conditional(&unary.expr);
        }
        if let ConditionalExpr::Parenthesized(parenthesized) = expression {
            self.read_conditional(&parenthesized.expr);
        }
        if let ConditionalExpr::Word(word) | ConditionalExpr::Regex(word) = expression {
            self.read_word(word);
            self.read_word_as_a_name(word);
        }
        if let ConditionalExpr::VarRef(reference) = expression {
            self.place(
                reference.name.as_str(),
                byte_range(reference.span),
                ShellVariablePlaceKind::NameInAnotherForm,
            );
        }
    }

    fn read_unset(&mut self, arguments: &[&Word], command_range: Range<usize>) {
        let mut options_end = false;
        let mut unsets_functions = false;
        for word in arguments {
            let text = static_word_text(word, self.source);
            match text.as_deref() {
                Some("--") if !options_end => options_end = true,
                Some(option) if !options_end && option.len() > 1 && option.starts_with('-') => {
                    unsets_functions |= option.contains('f');
                }
                Some(operand) => {
                    options_end = true;
                    if unsets_functions {
                        continue;
                    }
                    if is_a_variable_name(operand) {
                        self.place(
                            name_before_subscript(operand),
                            byte_range(word.span),
                            ShellVariablePlaceKind::NameInAnotherForm,
                        );
                    } else {
                        self.computed(ComputedNameUse::UnsetOfAComputedName, command_range.clone());
                    }
                }
                None => {
                    options_end = true;
                    if !unsets_functions {
                        self.computed(ComputedNameUse::UnsetOfAComputedName, command_range.clone());
                    }
                }
            }
        }
    }

    fn read_named_assignments(
        &mut self,
        command: &str,
        options_with_an_argument: &str,
        arguments: &[&Word],
        command_range: Range<usize>,
        command_word_range: Range<usize>,
    ) {
        let mut assigned: Vec<Option<String>> = Vec::new();
        let mut operands: Vec<Option<String>> = Vec::new();
        let mut options_end = false;
        let mut index = 0;
        while let Some(word) = arguments.get(index) {
            index += 1;
            let text = static_word_text(word, self.source).map(|text| text.into_owned());
            let option = match text {
                Some(option) if !options_end && option.len() > 1 && option.starts_with('-') => {
                    option
                }
                text => {
                    operands.push(text);
                    options_end = true;
                    continue;
                }
            };
            if option == "--" {
                options_end = true;
                continue;
            }
            let letters = &option[1..];
            let Some((position, letter)) = letters
                .char_indices()
                .find(|(_, letter)| options_with_an_argument.contains(*letter))
            else {
                continue;
            };
            let names_a_variable = matches!((command, letter), ("read", 'a') | ("printf", 'v'));
            let attached = &letters[position + letter.len_utf8()..];
            let argument = if attached.is_empty() {
                let next = arguments
                    .get(index)
                    .map(|word| static_word_text(word, self.source).map(|text| text.into_owned()));
                index += 1;
                next
            } else {
                Some(Some(attached.to_owned()))
            };
            if names_a_variable {
                assigned.extend(argument);
            }
        }
        match command {
            "getopts" => assigned.extend(operands.into_iter().nth(1)),
            "mapfile" | "readarray" => assigned.extend(operands.pop()),
            "read" => assigned.extend(operands),
            _ => {}
        }
        let assigns_a_computed_name = assigned
            .iter()
            .any(|name| !name.as_deref().is_some_and(is_a_variable_name));
        if assigns_a_computed_name {
            self.computed(
                ComputedNameUse::AssignmentToAComputedName(command.to_owned()),
                command_range,
            );
        } else if command == "read" && assigned.is_empty() {
            self.place(
                "REPLY",
                command_word_range,
                ShellVariablePlaceKind::Assignment,
            );
        }
    }

    fn read_declaration(&mut self, command: &str, declaration: &NormalizedDeclaration<'_>) {
        for operand in declaration.operands {
            let word = match operand {
                DeclOperand::Flag(word) | DeclOperand::Dynamic(word) => word,
                DeclOperand::Name(_) | DeclOperand::Assignment(_) => continue,
            };
            match static_word_text(word, self.source).as_deref() {
                Some(option) if option.starts_with('-') || option.starts_with('+') => {}
                Some(operand) => {
                    let name = operand
                        .split_once('=')
                        .map_or(operand, |(name, _)| name.strip_suffix('+').unwrap_or(name));
                    if is_a_variable_name(name) {
                        self.place(
                            name_before_subscript(name),
                            byte_range(word.span),
                            ShellVariablePlaceKind::NameInAnotherForm,
                        );
                    } else {
                        self.computed(
                            ComputedNameUse::AssignmentToAComputedName(command.to_owned()),
                            declaration_range(declaration),
                        );
                    }
                }
                None => {
                    self.computed(
                        ComputedNameUse::AssignmentToAComputedName(command.to_owned()),
                        declaration_range(declaration),
                    );
                }
            }
        }
        if declaration_lists_variables(self.source, declaration.operands) {
            self.computed(
                ComputedNameUse::VariableListing(command.to_owned()),
                declaration_range(declaration),
            );
        }
    }

    fn read_words_of(&mut self, command: &Command) {
        if let Command::Simple(simple) = command {
            self.read_word(&simple.name);
            for word in &simple.args {
                self.read_word(word);
            }
            self.read_assignments(&simple.assignments);
        }
        if let Command::Decl(declaration) = command {
            for operand in &declaration.operands {
                if let DeclOperand::Flag(word) | DeclOperand::Dynamic(word) = operand {
                    self.read_word(word);
                }
                if let DeclOperand::Assignment(assignment) = operand {
                    self.read_assignments(std::slice::from_ref(assignment));
                }
            }
            self.read_assignments(&declaration.assignments);
        }
        if let Command::Compound(CompoundCommand::For(for_command)) = command {
            for word in for_command.words.iter().flatten() {
                self.read_word(word);
            }
        }
        if let Command::Compound(CompoundCommand::Select(select)) = command {
            for word in &select.words {
                self.read_word(word);
            }
        }
        if let Command::Compound(CompoundCommand::Case(case)) = command {
            self.read_word(&case.word);
        }
        if let Command::Compound(CompoundCommand::Conditional(conditional)) = command {
            self.read_conditional(&conditional.expression);
        }
    }

    fn read_assignments(&mut self, assignments: &[Assignment]) {
        for assignment in assignments {
            if let AssignmentValue::Scalar(word) = &assignment.value {
                self.read_word(word);
            }
            if let AssignmentValue::Compound(array) = &assignment.value {
                for element in &array.elements {
                    self.read_word(&element.value().word);
                }
            }
        }
    }

    fn read_word(&mut self, word: &Word) {
        self.read_word_parts(&word.parts);
    }

    fn read_optional_word(&mut self, word: Option<&Word>) {
        if let Some(word) = word {
            self.read_word(word);
        }
    }

    fn read_word_parts(&mut self, parts: &[WordPartNode]) {
        for part in parts {
            let part_range = byte_range(part.span);
            if let WordPart::DoubleQuoted { parts, .. } = &part.kind {
                self.read_word_parts(parts);
            }
            if let WordPart::IndirectExpansion {
                operand_word_ast, ..
            } = &part.kind
            {
                self.computed(ComputedNameUse::IndirectExpansion, part_range.clone());
                self.read_optional_word(operand_word_ast.as_deref());
            }
            if let WordPart::PrefixMatch { prefix, .. } = &part.kind {
                self.computed(
                    ComputedNameUse::NamesWithPrefix(prefix.as_str().to_owned()),
                    part_range.clone(),
                );
            }
            if let WordPart::ParameterExpansion {
                operand_word_ast, ..
            } = &part.kind
            {
                self.read_optional_word(operand_word_ast.as_deref());
            }
            if let WordPart::Parameter(expansion) = &part.kind
                && let ParameterExpansionSyntax::Bourne(bourne) = &expansion.syntax
            {
                self.read_bourne_parameter_expansion(bourne, part_range);
            }
        }
    }

    fn read_bourne_parameter_expansion(
        &mut self,
        expansion: &BourneParameterExpansion,
        part_range: Range<usize>,
    ) {
        if let BourneParameterExpansion::Indirect {
            operand_word_ast, ..
        } = expansion
        {
            self.computed(ComputedNameUse::IndirectExpansion, part_range.clone());
            self.read_optional_word(operand_word_ast.as_deref());
        }
        if let BourneParameterExpansion::PrefixMatch { prefix, .. } = expansion {
            self.computed(
                ComputedNameUse::NamesWithPrefix(prefix.as_str().to_owned()),
                part_range,
            );
        }
        if let BourneParameterExpansion::Operation {
            operand_word_ast, ..
        } = expansion
        {
            self.read_optional_word(operand_word_ast.as_deref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_of_a_script_with_many_templates_gives_only_the_templates_in_it() {
        const LINE: &str = "echo ${{ a }}\n";
        const TEMPLATE: Range<usize> = 5..13;
        for line_count in [10, 1000] {
            let templates = template_ranges(&LINE.repeat(line_count));
            let last_line = (line_count - 1) * LINE.len();
            let last_template = last_line + TEMPLATE.start..last_line + TEMPLATE.end;
            similar_asserts::assert_eq!(
                actual: [
                    last_line..last_line + 4,
                    last_line..last_line + LINE.len(),
                    last_template.start + 1..last_template.start + 1,
                    last_template.end..last_template.end + 1,
                    last_line - 5..last_template.start + 1,
                ]
                .map(|range| templates_in_range(&templates, &range).to_vec()),
                expected: [
                    vec![],
                    vec![last_template.clone()],
                    vec![last_template.clone()],
                    vec![],
                    vec![
                        last_template.start - LINE.len()..last_template.end - LINE.len(),
                        last_template.clone(),
                    ],
                ]
            );
        }
    }
}
