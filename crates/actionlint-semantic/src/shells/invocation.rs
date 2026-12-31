use std::ops::Range;

use actionlint_diagnostics::CloseSpelling;
use actionlint_diagnostics::single_close_spelling;

use crate::shells::dialect::ShellDialect;
use crate::shells::options::ShellCommandOptions;
use crate::shells::options::ShellOptionGroup;
use crate::shells::options::ShellOptionSetting;
use crate::shells::options::ShellOptionState;

const SCRIPT_PATH_PLACEHOLDER: &str = "{0}";
const TEMPLATE_EXPRESSION_OPENER: &str = "${{";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellCommandOrigin {
    RunnerDefault,
    Selected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellArgumentPlatform {
    Unix,
    WindowsOrUndetermined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsupportedShellInvocation {
    UnrecognizedInterpreter,
    UndeterminedArguments(UndeterminedShellArguments),
    RunBlockIsNotReadAsScriptFile(ShellInputOtherThanTheScriptFile),
}

/// Bash and POSIX sh read their commands from the first operand as a script file, from the
/// operand after `-c` as a command string, or from standard input after `-s` or without operands.
/// `--help` and `--version` print and exit. Another interpreter can take its program from an
/// option, such as `python -c` or `node --eval`.
///
/// - [Invoking Bash][bash-invocation]
/// - [`sh` in POSIX][posix-sh]
///
/// [bash-invocation]: https://www.gnu.org/software/bash/manual/html_node/Invoking-Bash.html
/// [posix-sh]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellInputOtherThanTheScriptFile {
    ScriptPathAsTheCommandString,
    CommandStringOtherThanTheScriptPath,
    StandardInput,
    ScriptFileOtherThanTheScriptPath,
    NoOperand,
    HelpOrVersionOutput,
    ProgramFromAnInterpreterOption,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndeterminedShellArguments {
    TemplateExpression,
    SingleQuoteOutsideUnixArgumentRules,
    OptionOutsideTheInterpreterTable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellInvocation {
    ReadsRunBlockAsScriptFile {
        dialect: ShellDialect,
        shell_command_options: ShellCommandOptions,
    },
    StopsBeforeTheScript(InvalidShellArguments),
    Unsupported(UnsupportedShellInvocation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidShellArguments {
    pub dialect: ShellDialect,
    pub byte_range_in_command: Range<usize>,
    pub problem: InvalidShellArgument,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidShellArgument {
    UnknownShortOption {
        written: String,
        known_letters: Vec<char>,
    },
    UnknownLongOption {
        written: String,
        closest: Option<CloseSpelling<'static>>,
    },
    InvalidOptionValue {
        option: String,
        group: ShellOptionGroup,
        value: String,
        closest: Option<CloseSpelling<'static>>,
    },
    MissingOptionNameListsTheOptions {
        option: String,
        group: ShellOptionGroup,
    },
    MissingFileName {
        option: String,
    },
    LongOptionAfterShortOption {
        long_option: String,
        first_short_option: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionBehavior {
    NoEffect,
    FixedSetOption(&'static str),
    ChosenOption(ShellOptionGroup, &'static [&'static str]),
    ArgumentWithoutEffect,
    ReadsCommandText,
    ReadsStandardInput,
    EndsLongOptions,
}

#[derive(Debug, Clone, Copy)]
struct InterpreterOption {
    short: Option<char>,
    long: Option<&'static str>,
    behavior: OptionBehavior,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnknownOptionPolicy {
    Invalid,
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LongOptionOrder {
    BeforeShortOptions,
    Unrestricted,
}

struct InterpreterDefinition {
    dialect: ShellDialect,
    executables: [&'static str; 2],
    options: &'static [InterpreterOption],
    unknown_options: UnknownOptionPolicy,
    long_option_order: LongOptionOrder,
    default_arguments: &'static [&'static str],
    implicit_arguments: &'static [&'static str],
}

const fn short(name: char, behavior: OptionBehavior) -> InterpreterOption {
    InterpreterOption {
        short: Some(name),
        long: None,
        behavior,
    }
}

const fn long(name: &'static str, behavior: OptionBehavior) -> InterpreterOption {
    InterpreterOption {
        short: None,
        long: Some(name),
        behavior,
    }
}

pub(crate) const BASH_SET_OPTION_NAMES: &[&str] = &[
    "allexport",
    "braceexpand",
    "emacs",
    "errexit",
    "errtrace",
    "functrace",
    "hashall",
    "histexpand",
    "history",
    "igncr",
    "ignoreeof",
    "interactive-comments",
    "keyword",
    "monitor",
    "noclobber",
    "noexec",
    "noglob",
    "nolog",
    "notify",
    "nounset",
    "onecmd",
    "physical",
    "pipefail",
    "posix",
    "privileged",
    "verbose",
    "vi",
    "xtrace",
];

pub(crate) const BASH_SHOPT_OPTION_NAMES: &[&str] = &[
    "array_expand_once",
    "assoc_expand_once",
    "autocd",
    "bash_source_fullpath",
    "cdable_vars",
    "cdspell",
    "checkhash",
    "checkjobs",
    "checkwinsize",
    "cmdhist",
    "compat31",
    "compat32",
    "compat40",
    "compat41",
    "compat42",
    "compat43",
    "compat44",
    "completion_strip_exe",
    "complete_fullquote",
    "direxpand",
    "dirspell",
    "dotglob",
    "execfail",
    "expand_aliases",
    "extdebug",
    "extglob",
    "extquote",
    "failglob",
    "force_fignore",
    "globasciiranges",
    "globskipdots",
    "globstar",
    "gnu_errfmt",
    "histappend",
    "histreedit",
    "histverify",
    "hostcomplete",
    "huponexit",
    "inherit_errexit",
    "interactive_comments",
    "lastpipe",
    "lithist",
    "localvar_inherit",
    "localvar_unset",
    "login_shell",
    "mailwarn",
    "no_empty_cmd_completion",
    "nocaseglob",
    "nocasematch",
    "noexpand_translation",
    "nullglob",
    "patsub_replacement",
    "progcomp",
    "progcomp_alias",
    "promptvars",
    "restricted_shell",
    "shift_verbose",
    "sourcepath",
    "varredir_close",
    "xpg_echo",
];

pub(crate) const POSIX_SET_OPTION_NAMES: &[&str] = &[
    "errexit",
    "nounset",
    "xtrace",
    "noglob",
    "verbose",
    "noexec",
    "allexport",
    "noclobber",
];

const BASH_OPTIONS: &[InterpreterOption] = &[
    short('a', OptionBehavior::FixedSetOption("allexport")),
    short('b', OptionBehavior::FixedSetOption("notify")),
    short('B', OptionBehavior::FixedSetOption("braceexpand")),
    short('C', OptionBehavior::FixedSetOption("noclobber")),
    short('e', OptionBehavior::FixedSetOption("errexit")),
    short('E', OptionBehavior::FixedSetOption("errtrace")),
    short('f', OptionBehavior::FixedSetOption("noglob")),
    short('h', OptionBehavior::FixedSetOption("hashall")),
    short('H', OptionBehavior::FixedSetOption("histexpand")),
    short('k', OptionBehavior::FixedSetOption("keyword")),
    short('m', OptionBehavior::FixedSetOption("monitor")),
    short('n', OptionBehavior::FixedSetOption("noexec")),
    short('p', OptionBehavior::FixedSetOption("privileged")),
    short('t', OptionBehavior::FixedSetOption("onecmd")),
    short('T', OptionBehavior::FixedSetOption("functrace")),
    short('u', OptionBehavior::FixedSetOption("nounset")),
    short('v', OptionBehavior::FixedSetOption("verbose")),
    short('x', OptionBehavior::FixedSetOption("xtrace")),
    short('P', OptionBehavior::FixedSetOption("physical")),
    short('i', OptionBehavior::NoEffect),
    short('l', OptionBehavior::NoEffect),
    short('r', OptionBehavior::NoEffect),
    short('D', OptionBehavior::NoEffect),
    short('c', OptionBehavior::ReadsCommandText),
    short('s', OptionBehavior::ReadsStandardInput),
    short(
        'o',
        OptionBehavior::ChosenOption(ShellOptionGroup::Set, BASH_SET_OPTION_NAMES),
    ),
    short(
        'O',
        OptionBehavior::ChosenOption(ShellOptionGroup::Shopt, BASH_SHOPT_OPTION_NAMES),
    ),
    long("debug", OptionBehavior::NoEffect),
    long("protected", OptionBehavior::NoEffect),
    long("noprofile", OptionBehavior::NoEffect),
    long("norc", OptionBehavior::NoEffect),
    long("login", OptionBehavior::NoEffect),
    long("restricted", OptionBehavior::NoEffect),
    long("verbose", OptionBehavior::NoEffect),
    long("debugger", OptionBehavior::NoEffect),
    long("noediting", OptionBehavior::NoEffect),
    long("nolineediting", OptionBehavior::NoEffect),
    long("wordexp", OptionBehavior::NoEffect),
    long("pretty-print", OptionBehavior::NoEffect),
    long("dump-strings", OptionBehavior::NoEffect),
    long("dump-po-strings", OptionBehavior::NoEffect),
    long("help", OptionBehavior::EndsLongOptions),
    long("version", OptionBehavior::EndsLongOptions),
    long("posix", OptionBehavior::FixedSetOption("posix")),
    long("rcfile", OptionBehavior::ArgumentWithoutEffect),
    long("init-file", OptionBehavior::ArgumentWithoutEffect),
];

const SH_OPTIONS: &[InterpreterOption] = &[
    short('e', OptionBehavior::FixedSetOption("errexit")),
    short('u', OptionBehavior::FixedSetOption("nounset")),
    short('x', OptionBehavior::FixedSetOption("xtrace")),
    short('f', OptionBehavior::FixedSetOption("noglob")),
    short('v', OptionBehavior::FixedSetOption("verbose")),
    short('n', OptionBehavior::FixedSetOption("noexec")),
    short('a', OptionBehavior::FixedSetOption("allexport")),
    short('C', OptionBehavior::FixedSetOption("noclobber")),
    short('c', OptionBehavior::ReadsCommandText),
    short('s', OptionBehavior::ReadsStandardInput),
    short(
        'o',
        OptionBehavior::ChosenOption(ShellOptionGroup::Set, POSIX_SET_OPTION_NAMES),
    ),
];

/// The default argument lists follow the runner, and the implicit `bash` list takes the argument
/// format of `sh`.
///
/// - `bash`: [`ScriptHandlerHelpers.cs`, line 18][bash-arguments]
/// - `sh`: [`ScriptHandlerHelpers.cs`, line 19][sh-arguments]
/// - The implicit `bash`: [`ScriptHandler.cs`, lines 200 to 203][implicit-bash]
///
/// [bash-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L18
/// [sh-arguments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L19
/// [implicit-bash]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L200-L203
const DEFINITIONS: [InterpreterDefinition; 2] = [
    InterpreterDefinition {
        dialect: ShellDialect::Bash,
        executables: ["bash", "bash.exe"],
        options: BASH_OPTIONS,
        unknown_options: UnknownOptionPolicy::Invalid,
        long_option_order: LongOptionOrder::BeforeShortOptions,
        default_arguments: &[
            "--noprofile",
            "--norc",
            "-e",
            "-o",
            "pipefail",
            SCRIPT_PATH_PLACEHOLDER,
        ],
        implicit_arguments: &["-e", SCRIPT_PATH_PLACEHOLDER],
    },
    InterpreterDefinition {
        dialect: ShellDialect::Sh,
        executables: ["sh", "sh.exe"],
        options: SH_OPTIONS,
        unknown_options: UnknownOptionPolicy::Undetermined,
        long_option_order: LongOptionOrder::Unrestricted,
        default_arguments: &["-e", SCRIPT_PATH_PLACEHOLDER],
        implicit_arguments: &["-e", SCRIPT_PATH_PLACEHOLDER],
    },
];

pub(crate) fn shell_interpreter_name(command: &str) -> &str {
    executable_name(
        command
            .split_once(' ')
            .map_or(command, |(program, _)| program),
    )
}

fn interpreter_definition(interpreter: &str) -> Option<&'static InterpreterDefinition> {
    DEFINITIONS.iter().find(|definition| {
        definition
            .executables
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(interpreter))
    })
}

pub(crate) fn sh_family_dialect(interpreter: &str) -> Option<ShellDialect> {
    interpreter_definition(interpreter).map(|definition| definition.dialect)
}

/// The runner substitutes the path of the run block for `{0}` in a shell command with arguments,
/// and an interpreter reads that path as its script unless an option before it hands the
/// interpreter a program of its own, such as `python -c`, `node -e` or `pwsh -Command`.
///
/// - [`ScriptHandler.cs`, line 243][format-string]
///
/// [format-string]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L243
pub fn interpreter_reads_script_file(command: &str) -> bool {
    let Some((_, arguments)) = command.split_once(' ') else {
        return true;
    };
    let arguments = split_arguments(arguments);
    let Some(script_position) = arguments
        .iter()
        .position(|argument| argument.text.contains(SCRIPT_PATH_PLACEHOLDER))
    else {
        return false;
    };
    let interpreter = shell_interpreter_name(command).to_ascii_lowercase();
    let interpreter = interpreter.strip_suffix(".exe").unwrap_or(&interpreter);
    if matches!(interpreter, "pwsh" | "powershell") {
        return powershell_reads_script_file(&arguments, script_position);
    }
    !arguments[..script_position]
        .iter()
        .any(|argument| hands_over_program(interpreter, &argument.text))
}

fn hands_over_program(interpreter: &str, argument: &str) -> bool {
    let short_options = argument
        .strip_prefix('-')
        .filter(|options| !options.starts_with('-'));
    if interpreter.starts_with("python") {
        return short_options.is_some_and(|options| {
            options
                .chars()
                .take_while(|option| !matches!(option, 'W' | 'X'))
                .any(|option| matches!(option, 'c' | 'm'))
        });
    }
    match interpreter {
        "node" | "nodejs" | "bun" => {
            matches!(argument, "-e" | "--eval" | "-p" | "--print")
                || argument.starts_with("--eval=")
                || argument.starts_with("--print=")
        }
        "deno" => argument == "eval",
        "ruby" => short_options.is_some_and(|options| options.contains('e')),
        "perl" => short_options.is_some_and(|options| options.contains(['e', 'E'])),
        "php" => matches!(argument, "-r" | "-R" | "-B" | "-E" | "-F"),
        _ => false,
    }
}

/// `-Command` runs its text and `-File` runs a file. The runner's own `pwsh` command dot-sources
/// the script path inside the text of `-Command`.
fn powershell_reads_script_file(arguments: &[ArgumentWord], script_position: usize) -> bool {
    let is_command_option = |argument: &ArgumentWord| {
        matches!(
            argument.text.to_ascii_lowercase().as_str(),
            "-command" | "-c" | "-encodedcommand" | "-ec" | "-e"
        )
    };
    let script_argument = &arguments[script_position];
    let in_command_text = script_position
        .checked_sub(1)
        .is_some_and(|previous| is_command_option(&arguments[previous]));
    let earlier = if in_command_text {
        &arguments[..script_position - 1]
    } else {
        &arguments[..script_position]
    };
    if earlier.iter().any(is_command_option) {
        return false;
    }
    if in_command_text {
        let text = script_argument.text.trim_start();
        return text.starts_with(". ") || text.starts_with("& ");
    }
    true
}

impl InterpreterDefinition {
    fn arguments(&self, origin: ShellCommandOrigin) -> &'static [&'static str] {
        match origin {
            ShellCommandOrigin::RunnerDefault => self.implicit_arguments,
            ShellCommandOrigin::Selected => self.default_arguments,
        }
    }
}

/// The runner supplies its built-in arguments only for a bare shell name.
/// See ScriptHandlerHelpers.GetScriptArgumentsFormat in actions/runner.
pub(crate) fn invocation_template(command: &str, origin: ShellCommandOrigin) -> String {
    let (command, arguments) = command.split_once(' ').unwrap_or((command, ""));
    let arguments = arguments.trim_start();
    if !arguments.is_empty() {
        return format!("{command} {arguments}");
    }

    if let Some(definition) = interpreter_definition(command) {
        return format!("{command} {}", definition.arguments(origin).join(" "));
    }
    let arguments = match command.to_ascii_lowercase().as_str() {
        "cmd" => r#"/D /E:ON /V:OFF /S /C "CALL "{0}"""#,
        "pwsh" | "powershell" => r#"-command ". '{0}'""#,
        "python" => SCRIPT_PATH_PLACEHOLDER,
        _ => return command.to_owned(),
    };
    format!("{command} {arguments}")
}

pub fn analyze_shell_invocation(
    command: &str,
    origin: ShellCommandOrigin,
    platform: ShellArgumentPlatform,
) -> ShellInvocation {
    let (program, arguments, has_arguments) = match command.split_once(' ') {
        Some((program, arguments)) => (program, arguments, !arguments.trim_start().is_empty()),
        None => (command, "", false),
    };
    let Some(definition) = interpreter_definition(shell_interpreter_name(command)) else {
        return ShellInvocation::Unsupported(UnsupportedShellInvocation::UnrecognizedInterpreter);
    };
    if platform != ShellArgumentPlatform::Unix && arguments.contains('\'') {
        return ShellInvocation::Unsupported(UnsupportedShellInvocation::UndeterminedArguments(
            UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules,
        ));
    }
    let arguments: Vec<ArgumentWord> = if has_arguments {
        split_arguments(arguments)
            .into_iter()
            .map(|word| word.shift_by(program.len() + 1))
            .collect()
    } else {
        definition
            .arguments(origin)
            .iter()
            .map(|argument| ArgumentWord {
                text: (*argument).to_owned(),
                byte_range: 0..program.len(),
            })
            .collect()
    };
    match read_arguments(definition, &arguments) {
        ArgumentOutcome::ScriptFile(settings) => ShellInvocation::ReadsRunBlockAsScriptFile {
            dialect: definition.dialect,
            shell_command_options: ShellCommandOptions::from_invocation_settings(&settings),
        },
        ArgumentOutcome::OtherInput(input) => ShellInvocation::Unsupported(
            UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(input),
        ),
        ArgumentOutcome::Invalid {
            byte_range_in_command,
            problem,
        } => ShellInvocation::StopsBeforeTheScript(InvalidShellArguments {
            dialect: definition.dialect,
            byte_range_in_command,
            problem,
        }),
        ArgumentOutcome::Undetermined(reason) => {
            ShellInvocation::Unsupported(UnsupportedShellInvocation::UndeterminedArguments(reason))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ArgumentWord {
    text: String,
    byte_range: Range<usize>,
}

impl ArgumentWord {
    fn shift_by(self, offset: usize) -> Self {
        Self {
            byte_range: self.byte_range.start + offset..self.byte_range.end + offset,
            ..self
        }
    }
}

fn executable_name(program: &str) -> &str {
    let normalized = program.trim_end_matches(['/', '\\']);
    normalized.rsplit(['/', '\\']).next().unwrap_or(normalized)
}

/// The tokenizer follows the .NET process argument rules that the runner applies on Unix. Single
/// quotes are literal, and backslashes escape double quotes by the C runtime rules.
///
/// - [`Process.Unix.cs` of .NET 9.0.0, lines 859 to 951][argument-parsing]
///
/// [argument-parsing]: https://github.com/dotnet/runtime/blob/9d5a6a9aa463d6d10b0b0ba6d5982cc82f363dc3/src/libraries/System.Diagnostics.Process/src/System/Diagnostics/Process.Unix.cs#L859-L951
fn split_arguments(text: &str) -> Vec<ArgumentWord> {
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    let byte_offset_of = |index: usize| {
        characters
            .get(index)
            .map_or(text.len(), |(offset, _)| *offset)
    };
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        while matches!(characters.get(index), Some((_, ' ' | '\t'))) {
            index += 1;
        }
        if index == characters.len() {
            break;
        }
        let start = byte_offset_of(index);
        let mut quoted = false;
        let mut value = String::new();
        let character_at = |index: usize| characters.get(index).map(|(_, character)| *character);
        while let Some(character) = character_at(index) {
            match character {
                '\\' => {
                    let mut backslashes = 0;
                    while character_at(index) == Some('\\') {
                        index += 1;
                        backslashes += 1;
                    }
                    if character_at(index) == Some('"') {
                        value.push_str(&"\\".repeat(backslashes / 2));
                        if backslashes % 2 != 0 {
                            value.push('"');
                            index += 1;
                        }
                    } else {
                        value.push_str(&"\\".repeat(backslashes));
                    }
                }
                '"' => {
                    if quoted && character_at(index + 1) == Some('"') {
                        value.push('"');
                        index += 1;
                    } else {
                        quoted = !quoted;
                    }
                    index += 1;
                }
                ' ' | '\t' if !quoted => break,
                other => {
                    value.push(other);
                    index += 1;
                }
            }
        }
        tokens.push(ArgumentWord {
            text: value,
            byte_range: start..byte_offset_of(index),
        });
    }
    tokens
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputSource {
    ScriptFile,
    CommandText,
    StandardInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ArgumentOutcome {
    ScriptFile(Vec<ShellOptionSetting>),
    OtherInput(ShellInputOtherThanTheScriptFile),
    Invalid {
        byte_range_in_command: Range<usize>,
        problem: InvalidShellArgument,
    },
    Undetermined(UndeterminedShellArguments),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionSign {
    Minus,
    Plus,
}

impl OptionSign {
    fn state(self) -> ShellOptionState {
        match self {
            Self::Minus => ShellOptionState::Enabled,
            Self::Plus => ShellOptionState::Disabled,
        }
    }

    fn character(self) -> char {
        match self {
            Self::Minus => '-',
            Self::Plus => '+',
        }
    }
}

fn read_arguments(
    definition: &InterpreterDefinition,
    arguments: &[ArgumentWord],
) -> ArgumentOutcome {
    let mut settings = Vec::new();
    let mut input = InputSource::ScriptFile;
    let mut first_short_option: Option<&str> = None;
    let mut ends_long_options = false;
    let mut index = 0;
    while let Some(word) = arguments.get(index) {
        index += 1;
        let argument = word.text.as_str();
        if ends_long_options && (!argument.starts_with("--") || argument == "--") {
            return ArgumentOutcome::OtherInput(
                ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
            );
        }
        if argument.contains(TEMPLATE_EXPRESSION_OPENER) {
            return ArgumentOutcome::Undetermined(UndeterminedShellArguments::TemplateExpression);
        }
        if argument == "--" {
            return positional_outcome(
                arguments.get(index).map(|word| word.text.as_str())
                    == Some(SCRIPT_PATH_PLACEHOLDER),
                input,
                settings,
            );
        }
        let sign = match argument.chars().next() {
            Some('-') if argument.chars().count() >= 2 => OptionSign::Minus,
            Some('+') if argument.chars().count() >= 2 => OptionSign::Plus,
            _ => {
                return positional_outcome(argument == SCRIPT_PATH_PLACEHOLDER, input, settings);
            }
        };
        let long_name = argument.strip_prefix("--");
        if let (Some(_), Some(first_short_option), LongOptionOrder::BeforeShortOptions) =
            (long_name, first_short_option, definition.long_option_order)
        {
            return ArgumentOutcome::Invalid {
                byte_range_in_command: word.byte_range.clone(),
                problem: InvalidShellArgument::LongOptionAfterShortOption {
                    long_option: argument.to_owned(),
                    first_short_option: first_short_option.to_owned(),
                },
            };
        }
        if long_name.is_none() && first_short_option.is_none() {
            first_short_option = Some(argument);
        }
        let names: Vec<OptionName> = match long_name {
            Some(name) => vec![OptionName::Long(name)],
            None => argument.chars().skip(1).map(OptionName::Short).collect(),
        };
        for name in names {
            let Some(option) = definition
                .options
                .iter()
                .find(|candidate| name.names(candidate))
            else {
                return match definition.unknown_options {
                    UnknownOptionPolicy::Invalid => unknown_option(definition, word, sign, name),
                    UnknownOptionPolicy::Undetermined => ArgumentOutcome::Undetermined(
                        UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
                    ),
                };
            };
            match option.behavior {
                OptionBehavior::NoEffect => {}
                OptionBehavior::FixedSetOption(name) => settings.push(ShellOptionSetting {
                    group: ShellOptionGroup::Set,
                    name,
                    state: sign.state(),
                }),
                OptionBehavior::ChosenOption(group, choices) => {
                    let Some(value) = arguments.get(index) else {
                        return missing_option_name(word, sign, name, group);
                    };
                    index += 1;
                    if value.text.contains(TEMPLATE_EXPRESSION_OPENER) {
                        return ArgumentOutcome::Undetermined(
                            UndeterminedShellArguments::TemplateExpression,
                        );
                    }
                    let Some(&chosen) = choices.iter().find(|choice| **choice == value.text) else {
                        return match definition.unknown_options {
                            UnknownOptionPolicy::Invalid => ArgumentOutcome::Invalid {
                                byte_range_in_command: value.byte_range.clone(),
                                problem: InvalidShellArgument::InvalidOptionValue {
                                    option: name.written(sign),
                                    group,
                                    value: value.text.clone(),
                                    closest: single_close_spelling(
                                        &value.text,
                                        choices.iter().copied(),
                                    ),
                                },
                            },
                            UnknownOptionPolicy::Undetermined => ArgumentOutcome::Undetermined(
                                UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
                            ),
                        };
                    };
                    settings.push(ShellOptionSetting {
                        group,
                        name: chosen,
                        state: sign.state(),
                    });
                }
                OptionBehavior::ArgumentWithoutEffect => {
                    let Some(value) = arguments.get(index) else {
                        return missing_file_name(word, sign, name);
                    };
                    index += 1;
                    if value.text.contains(TEMPLATE_EXPRESSION_OPENER) {
                        return ArgumentOutcome::Undetermined(
                            UndeterminedShellArguments::TemplateExpression,
                        );
                    }
                }
                OptionBehavior::ReadsCommandText => {
                    if sign == OptionSign::Minus {
                        input = InputSource::CommandText;
                    }
                }
                OptionBehavior::ReadsStandardInput => {
                    if sign == OptionSign::Minus {
                        input = InputSource::StandardInput;
                    }
                }
                OptionBehavior::EndsLongOptions => ends_long_options = true,
            }
        }
    }
    ArgumentOutcome::OtherInput(if ends_long_options {
        ShellInputOtherThanTheScriptFile::HelpOrVersionOutput
    } else {
        match input {
            InputSource::StandardInput => ShellInputOtherThanTheScriptFile::StandardInput,
            InputSource::ScriptFile | InputSource::CommandText => {
                ShellInputOtherThanTheScriptFile::NoOperand
            }
        }
    })
}

#[derive(Debug, Clone, Copy)]
enum OptionName<'argument> {
    Short(char),
    Long(&'argument str),
}

impl OptionName<'_> {
    fn names(self, option: &InterpreterOption) -> bool {
        match self {
            Self::Short(name) => option.short == Some(name),
            Self::Long(name) => option.long == Some(name),
        }
    }

    fn written(self, sign: OptionSign) -> String {
        match self {
            Self::Short(letter) => format!("{}{letter}", sign.character()),
            Self::Long(name) => format!("--{name}"),
        }
    }
}

fn unknown_option(
    definition: &InterpreterDefinition,
    word: &ArgumentWord,
    sign: OptionSign,
    name: OptionName<'_>,
) -> ArgumentOutcome {
    match name {
        OptionName::Short(_) => {
            let mut known_letters: Vec<char> = definition
                .options
                .iter()
                .filter_map(|option| option.short)
                .collect();
            known_letters
                .sort_by_key(|letter| (letter.to_ascii_lowercase(), letter.is_ascii_uppercase()));
            ArgumentOutcome::Invalid {
                byte_range_in_command: word.byte_range.clone(),
                problem: InvalidShellArgument::UnknownShortOption {
                    written: name.written(sign),
                    known_letters,
                },
            }
        }
        OptionName::Long(long) => {
            let known: Vec<&'static str> = definition
                .options
                .iter()
                .filter_map(|option| option.long)
                .collect();
            ArgumentOutcome::Invalid {
                byte_range_in_command: word.byte_range.clone(),
                problem: InvalidShellArgument::UnknownLongOption {
                    written: name.written(sign),
                    closest: single_close_spelling(long, known),
                },
            }
        }
    }
}

fn missing_option_name(
    word: &ArgumentWord,
    sign: OptionSign,
    name: OptionName<'_>,
    group: ShellOptionGroup,
) -> ArgumentOutcome {
    ArgumentOutcome::Invalid {
        byte_range_in_command: word.byte_range.clone(),
        problem: InvalidShellArgument::MissingOptionNameListsTheOptions {
            option: name.written(sign),
            group,
        },
    }
}

fn missing_file_name(
    word: &ArgumentWord,
    sign: OptionSign,
    name: OptionName<'_>,
) -> ArgumentOutcome {
    ArgumentOutcome::Invalid {
        byte_range_in_command: word.byte_range.clone(),
        problem: InvalidShellArgument::MissingFileName {
            option: name.written(sign),
        },
    }
}

fn positional_outcome(
    is_script_path: bool,
    input: InputSource,
    settings: Vec<ShellOptionSetting>,
) -> ArgumentOutcome {
    match (input, is_script_path) {
        (InputSource::ScriptFile, true) => ArgumentOutcome::ScriptFile(settings),
        (InputSource::ScriptFile, false) => ArgumentOutcome::OtherInput(
            ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath,
        ),
        (InputSource::CommandText, true) => ArgumentOutcome::OtherInput(
            ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString,
        ),
        (InputSource::CommandText, false) => ArgumentOutcome::OtherInput(
            ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath,
        ),
        (InputSource::StandardInput, _) => {
            ArgumentOutcome::OtherInput(ShellInputOtherThanTheScriptFile::StandardInput)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_diagnostics::SpellingDifference;

    #[test]
    fn interpreter_reads_script_file_unless_option_hands_program() {
        let commands = [
            "python",
            "python -u {0}",
            "python -c pass {0}",
            "python -Wc {0}",
            "node --eval=0 {0}",
            "node -r module {0}",
            "deno eval 0 {0}",
            "deno run {0}",
            "ruby -ne 0 {0}",
            "perl -E 0 {0}",
            "php -r 0 {0}",
            "pwsh -command \". '{0}'\"",
            "pwsh -Command \"Get-Content '{0}'\"",
            "pwsh -c 0 -File {0}",
            "lua -u",
        ];
        similar_asserts::assert_eq!(
            actual: commands
                .iter()
                .map(|command| (*command, interpreter_reads_script_file(command)))
                .collect::<Vec<_>>(),
            expected: vec![
                ("python", true),
                ("python -u {0}", true),
                ("python -c pass {0}", false),
                ("python -Wc {0}", true),
                ("node --eval=0 {0}", false),
                ("node -r module {0}", true),
                ("deno eval 0 {0}", false),
                ("deno run {0}", true),
                ("ruby -ne 0 {0}", false),
                ("perl -E 0 {0}", false),
                ("php -r 0 {0}", false),
                ("pwsh -command \". '{0}'\"", true),
                ("pwsh -Command \"Get-Content '{0}'\"", false),
                ("pwsh -c 0 -File {0}", false),
                ("lua -u", false),
            ]
        );
    }

    fn shell_command_options_of(
        command: &str,
        origin: ShellCommandOrigin,
    ) -> Option<Option<String>> {
        match analyze_shell_invocation(command, origin, ShellArgumentPlatform::Unix) {
            ShellInvocation::ReadsRunBlockAsScriptFile {
                shell_command_options,
                ..
            } => Some(shell_command_options.command_line()),
            ShellInvocation::StopsBeforeTheScript(_) | ShellInvocation::Unsupported(_) => None,
        }
    }

    fn selected_shell_command_options(command: &str) -> Option<Option<String>> {
        shell_command_options_of(command, ShellCommandOrigin::Selected)
    }

    fn unsupported(command: &str, platform: ShellArgumentPlatform) -> UnsupportedShellInvocation {
        match analyze_shell_invocation(command, ShellCommandOrigin::Selected, platform) {
            ShellInvocation::Unsupported(reason) => reason,
            ShellInvocation::ReadsRunBlockAsScriptFile { .. }
            | ShellInvocation::StopsBeforeTheScript(_) => {
                panic!("{command} was analyzable")
            }
        }
    }

    fn invalid(command: &str) -> (&str, InvalidShellArgument) {
        match analyze_shell_invocation(
            command,
            ShellCommandOrigin::Selected,
            ShellArgumentPlatform::Unix,
        ) {
            ShellInvocation::StopsBeforeTheScript(InvalidShellArguments {
                byte_range_in_command,
                problem,
                ..
            }) => (&command[byte_range_in_command], problem),
            ShellInvocation::ReadsRunBlockAsScriptFile { .. } | ShellInvocation::Unsupported(_) => {
                panic!("{command} starts the shell")
            }
        }
    }

    #[test]
    fn runner_argument_defaults_decide_shell_options() {
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash "), expected:selected_shell_command_options("bash"));
        let selected = |name| invocation_template(name, ShellCommandOrigin::Selected);
        similar_asserts::assert_eq!(actual:selected("bash "),expected:"bash --noprofile --norc -e -o pipefail {0}");
        similar_asserts::assert_eq!(actual:selected("bash    -x {0}"),expected:"bash -x {0}");
        similar_asserts::assert_eq!(actual:selected("sh"),expected:"sh -e {0}");
        similar_asserts::assert_eq!(actual:selected("python"),expected:"python {0}");
        similar_asserts::assert_eq!(actual:selected("pwsh"),expected:r#"pwsh -command ". '{0}'""#);
        similar_asserts::assert_eq!(actual:selected("powershell"),expected:r#"powershell -command ". '{0}'""#);
        similar_asserts::assert_eq!(actual:selected("cmd"),expected:r#"cmd /D /E:ON /V:OFF /S /C "CALL "{0}"""#);

        similar_asserts::assert_eq!(
            actual: shell_command_options_of("bash", ShellCommandOrigin::Selected),
            expected: Some(Some("set -e -o pipefail".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: shell_command_options_of("bash", ShellCommandOrigin::RunnerDefault),
            expected: Some(Some("set -e".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: shell_command_options_of("sh", ShellCommandOrigin::Selected),
            expected: Some(Some("set -e".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: shell_command_options_of("sh", ShellCommandOrigin::RunnerDefault),
            expected: Some(Some("set -e".to_owned()))
        );
    }

    #[test]
    fn dialects_follow_bare_executable_name() {
        let dialect_of = |command: &str| match analyze_shell_invocation(
            command,
            ShellCommandOrigin::Selected,
            ShellArgumentPlatform::Unix,
        ) {
            ShellInvocation::ReadsRunBlockAsScriptFile { dialect, .. } => Some(dialect),
            ShellInvocation::StopsBeforeTheScript(_) | ShellInvocation::Unsupported(_) => None,
        };
        similar_asserts::assert_eq!(actual: dialect_of("BASH"), expected: Some(ShellDialect::Bash));
        similar_asserts::assert_eq!(actual: dialect_of("/usr/bin/bash {0}"), expected: Some(ShellDialect::Bash));
        similar_asserts::assert_eq!(
            actual: dialect_of("C:\\Git\\bin\\bash.exe {0}"),
            expected: Some(ShellDialect::Bash)
        );
        similar_asserts::assert_eq!(actual: dialect_of("SH"), expected: Some(ShellDialect::Sh));
        similar_asserts::assert_eq!(actual: dialect_of("/bin/sh/"), expected: Some(ShellDialect::Sh));
        similar_asserts::assert_eq!(actual: dialect_of("pwsh"), expected: None);
        similar_asserts::assert_eq!(actual: dialect_of("dash {0}"), expected: None);
        similar_asserts::assert_eq!(
            actual: unsupported("python {0}", ShellArgumentPlatform::Unix),
            expected: UnsupportedShellInvocation::UnrecognizedInterpreter
        );
    }

    #[test]
    fn interpreter_name_is_bare_first_word_and_names_dialect() {
        let names: Vec<(&str, &str, Option<ShellDialect>)> = [
            "python {0}",
            "pwsh",
            "/usr/bin/bash -e {0}",
            "C:\\Git\\bin\\BASH.EXE {0}",
            "/bin/sh/",
        ]
        .into_iter()
        .map(|command| {
            let name = shell_interpreter_name(command);
            (command, name, sh_family_dialect(name))
        })
        .collect();
        similar_asserts::assert_eq!(
            actual: names,
            expected: [
                ("python {0}", "python", None),
                ("pwsh", "pwsh", None),
                ("/usr/bin/bash -e {0}", "bash", Some(ShellDialect::Bash)),
                ("C:\\Git\\bin\\BASH.EXE {0}", "BASH.EXE", Some(ShellDialect::Bash)),
                ("/bin/sh/", "sh", Some(ShellDialect::Sh)),
            ]
        );
    }

    #[test]
    fn explicit_arguments_replace_defaults() {
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash {0}"), expected: Some(None));
        similar_asserts::assert_eq!(actual: selected_shell_command_options("sh {0}"), expected: Some(None));
        similar_asserts::assert_eq!(
            actual: selected_shell_command_options("bash --noprofile --norc -eo pipefail {0}"),
            expected: Some(Some("set -e -o pipefail".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: selected_shell_command_options("bash -e {0}"),
            expected: Some(Some("set -e".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: selected_shell_command_options("sh -eu {0}"),
            expected: Some(Some("set -eu".to_owned()))
        );
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash -- {0}"), expected: Some(None));
        similar_asserts::assert_eq!(
            actual: selected_shell_command_options("bash -e -- {0}"),
            expected: Some(Some("set -e".to_owned()))
        );
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash -i -l -r -D {0}"), expected: Some(None));
        similar_asserts::assert_eq!(
            actual: selected_shell_command_options("bash --posix {0}"),
            expected: Some(Some("set -o posix".to_owned()))
        );
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash --rcfile x.rc {0}"), expected: Some(None));
    }

    #[test]
    fn shell_options_follow_bash_initial_state() {
        let cases = [
            ("bash -euo pipefail +e +o pipefail {0}", Some("set -u")),
            ("bash +B {0}", Some("set +B")),
            (
                "bash -O extglob -O nullglob +O extglob {0}",
                Some("shopt -s extglob; shopt -s nullglob; shopt -u extglob"),
            ),
            ("bash -e -O extglob +e {0}", Some("shopt -s extglob")),
            (
                "bash -o posix +o posix {0}",
                Some("set -o posix; set +o posix"),
            ),
            ("bash -o emacs -o vi +o emacs {0}", None),
            ("bash -o emacs -o vi {0}", Some("set -o vi")),
            (
                "bash -o posix +O inherit_errexit {0}",
                Some("set -o posix; shopt -u inherit_errexit"),
            ),
            (
                "bash -O inherit_errexit -o posix +o posix {0}",
                Some("shopt -s inherit_errexit; set -o posix; set +o posix"),
            ),
            (
                "bash -o pipefail -e {0}",
                Some("set -o pipefail -o errexit"),
            ),
            ("bash -e +u -o pipefail {0}", Some("set -e -o pipefail")),
            ("bash +e +u {0}", None),
            ("bash +x +f -C {0}", Some("set -C")),
            ("bash -u +B -x {0}", Some("set -u; set +B; set -x")),
            ("sh -o noclobber -x {0}", Some("set -Cx")),
        ];
        for (command, expected) in cases {
            similar_asserts::assert_eq!(
                actual: selected_shell_command_options(command),
                expected: Some(expected.map(str::to_owned)),
                "{command}"
            );
        }
    }

    fn few_edits_to(candidate: &'static str) -> Option<CloseSpelling<'static>> {
        Some(CloseSpelling {
            candidate,
            difference: SpellingDifference::FewEdits,
        })
    }

    #[test]
    fn bash_rejects_what_real_bash_rejects() {
        let unknown_short = |written: &str| InvalidShellArgument::UnknownShortOption {
            written: written.to_owned(),
            known_letters: "abBcCDeEfhHiklmnoOpPrstTuvx".chars().collect(),
        };
        let cases = [
            (
                "bash -euo -pipefail {0}",
                "-pipefail",
                InvalidShellArgument::InvalidOptionValue {
                    option: "-o".to_owned(),
                    group: ShellOptionGroup::Set,
                    value: "-pipefail".to_owned(),
                    closest: few_edits_to("pipefail"),
                },
            ),
            (
                "bash -o 'pipefail' {0}",
                "'pipefail'",
                InvalidShellArgument::InvalidOptionValue {
                    option: "-o".to_owned(),
                    group: ShellOptionGroup::Set,
                    value: "'pipefail'".to_owned(),
                    closest: few_edits_to("pipefail"),
                },
            ),
            (
                "bash -o future-option {0}",
                "future-option",
                InvalidShellArgument::InvalidOptionValue {
                    option: "-o".to_owned(),
                    group: ShellOptionGroup::Set,
                    value: "future-option".to_owned(),
                    closest: None,
                },
            ),
            (
                "bash +O definitely_not_a_shopt {0}",
                "definitely_not_a_shopt",
                InvalidShellArgument::InvalidOptionValue {
                    option: "+O".to_owned(),
                    group: ShellOptionGroup::Shopt,
                    value: "definitely_not_a_shopt".to_owned(),
                    closest: None,
                },
            ),
            (
                "bash -o \"pipefial\" {0}",
                "\"pipefial\"",
                InvalidShellArgument::InvalidOptionValue {
                    option: "-o".to_owned(),
                    group: ShellOptionGroup::Set,
                    value: "pipefial".to_owned(),
                    closest: few_edits_to("pipefail"),
                },
            ),
            (
                "bash --help --invalid-after-help {0}",
                "--invalid-after-help",
                InvalidShellArgument::UnknownLongOption {
                    written: "--invalid-after-help".to_owned(),
                    closest: None,
                },
            ),
            (
                "bash --bogus {0}",
                "--bogus",
                InvalidShellArgument::UnknownLongOption {
                    written: "--bogus".to_owned(),
                    closest: None,
                },
            ),
            (
                "bash --nrc {0}",
                "--nrc",
                InvalidShellArgument::UnknownLongOption {
                    written: "--nrc".to_owned(),
                    closest: few_edits_to("norc"),
                },
            ),
            (
                "bash -e --noprofile {0}",
                "--noprofile",
                InvalidShellArgument::LongOptionAfterShortOption {
                    long_option: "--noprofile".to_owned(),
                    first_short_option: "-e".to_owned(),
                },
            ),
            ("bash -z {0}", "-z", unknown_short("-z")),
            ("bash -eqx {0}", "-eqx", unknown_short("-q")),
            ("bash +z {0}", "+z", unknown_short("+z")),
            ("bash \"-ez\" {0}", "\"-ez\"", unknown_short("-z")),
            (
                "bash -e -o",
                "-o",
                InvalidShellArgument::MissingOptionNameListsTheOptions {
                    option: "-o".to_owned(),
                    group: ShellOptionGroup::Set,
                },
            ),
            (
                "bash -e -O",
                "-O",
                InvalidShellArgument::MissingOptionNameListsTheOptions {
                    option: "-O".to_owned(),
                    group: ShellOptionGroup::Shopt,
                },
            ),
            (
                "bash --rcfile",
                "--rcfile",
                InvalidShellArgument::MissingFileName {
                    option: "--rcfile".to_owned(),
                },
            ),
        ];
        for (command, word, problem) in cases {
            similar_asserts::assert_eq!(actual: invalid(command), expected: (word, problem), "{command}");
        }
        for (command, input) in [
            (
                "bash --help -z {0}",
                ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
            ),
            (
                "bash --version {0}",
                ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
            ),
            (
                "bash --help --norc {0}",
                ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
            ),
            (
                "bash --help",
                ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
            ),
            ("bash -e", ShellInputOtherThanTheScriptFile::NoOperand),
            (
                "bash -c {0}",
                ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString,
            ),
            (
                "bash -c 'echo' {0}",
                ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath,
            ),
            (
                "bash -s {0}",
                ShellInputOtherThanTheScriptFile::StandardInput,
            ),
            ("bash -s", ShellInputOtherThanTheScriptFile::StandardInput),
            (
                "bash script.sh {0}",
                ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath,
            ),
            (
                "bash -- script.sh",
                ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath,
            ),
            (
                "bash -e 'x' {0}",
                ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath,
            ),
        ] {
            similar_asserts::assert_eq!(
                actual: unsupported(command, ShellArgumentPlatform::Unix),
                expected: UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(input),
                "{command}"
            );
        }
    }

    #[test]
    fn plus_sign_input_options_keep_input() {
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash +c {0}"), expected: Some(None));
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash +s {0}"), expected: Some(None));
        similar_asserts::assert_eq!(actual: selected_shell_command_options("bash -e +s -s {0}"), expected: None);
    }

    #[test]
    fn open_expressions_and_unknown_posix_options_leave_arguments_undetermined() {
        use UndeterminedShellArguments::OptionOutsideTheInterpreterTable;
        use UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules;
        use UndeterminedShellArguments::TemplateExpression;
        let unix = ShellArgumentPlatform::Unix;
        for (command, reason) in [
            ("bash ${{ vars.FLAGS }} {0}", TemplateExpression),
            ("bash -o ${{ vars.OPTION }} {0}", TemplateExpression),
            ("bash -O ${{ vars.OPTION }} {0}", TemplateExpression),
            ("bash --rcfile ${{ vars.RC }} {0}", TemplateExpression),
            ("sh --posix {0}", OptionOutsideTheInterpreterTable),
            ("sh -z {0}", OptionOutsideTheInterpreterTable),
            ("sh -o pipefail {0}", OptionOutsideTheInterpreterTable),
        ] {
            similar_asserts::assert_eq!(
                actual: unsupported(command, unix),
                expected: UnsupportedShellInvocation::UndeterminedArguments(reason),
                "{command}"
            );
        }
        similar_asserts::assert_eq!(
            actual: invalid("sh -o"),
            expected: (
                "-o",
                InvalidShellArgument::MissingOptionNameListsTheOptions {
                    option: "-o".to_owned(),
                    group: ShellOptionGroup::Set,
                }
            )
        );
        similar_asserts::assert_eq!(
            actual: unsupported(
                "bash -e 'x' {0}",
                ShellArgumentPlatform::WindowsOrUndetermined
            ),
            expected: UnsupportedShellInvocation::UndeterminedArguments(SingleQuoteOutsideUnixArgumentRules)
        );
        assert!(matches!(
            analyze_shell_invocation(
                "bash -e {0}",
                ShellCommandOrigin::Selected,
                ShellArgumentPlatform::WindowsOrUndetermined,
            ),
            ShellInvocation::ReadsRunBlockAsScriptFile { .. }
        ));
    }

    #[test]
    fn arguments_split_like_unix_runner() {
        let cases: [(&str, &[&str]); 8] = [
            (r#"-o "pipefail" {0}"#, &["-o", "pipefail", "{0}"]),
            (r#"-o 'pipefail' {0}"#, &["-o", "'pipefail'", "{0}"]),
            (r#""a b" "" {0}"#, &["a b", "", "{0}"]),
            (r#""a\\" "b\\\"c""#, &["a\\", "b\\\"c"]),
            (r#"a\b"#, &["a\\b"]),
            (r#""a""b""#, &["a\"b"]),
            ("a\t b", &["a", "b"]),
            ("  ", &[]),
        ];
        for (text, expected) in cases {
            let words: Vec<String> = split_arguments(text)
                .into_iter()
                .map(|word| word.text)
                .collect();
            similar_asserts::assert_eq!(actual: words, expected: expected, "{text}");
        }
    }
}
