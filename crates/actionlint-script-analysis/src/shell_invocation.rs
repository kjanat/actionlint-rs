use crate::script_diagnostics::ShellDialect;
use crate::shell_startup::{ShellOptionGroup, ShellOptionSetting, ShellOptionState, ShellStartup};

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
    InvalidArguments,
    UndeterminedArguments,
    RunBlockIsNotReadAsScriptFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellInvocation {
    ReadsRunBlockAsScriptFile {
        dialect: ShellDialect,
        startup: ShellStartup,
    },
    Unsupported(UnsupportedShellInvocation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionBehavior {
    NoEffect,
    FixedSetOption(&'static str),
    ChosenSetOption(&'static [&'static str]),
    ChosenShoptOption(&'static [&'static str]),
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

const BASH_SET_OPTION_NAMES: &[&str] = &[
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

const BASH_SHOPT_OPTION_NAMES: &[&str] = &[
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

const POSIX_SET_OPTION_NAMES: &[&str] = &[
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
    short('o', OptionBehavior::ChosenSetOption(BASH_SET_OPTION_NAMES)),
    short(
        'O',
        OptionBehavior::ChosenShoptOption(BASH_SHOPT_OPTION_NAMES),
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
    short('o', OptionBehavior::ChosenSetOption(POSIX_SET_OPTION_NAMES)),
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
        default_arguments: &["-e", "-o", "pipefail", SCRIPT_PATH_PLACEHOLDER],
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

pub fn analyze_shell_invocation(
    command: &str,
    origin: ShellCommandOrigin,
    platform: ShellArgumentPlatform,
) -> ShellInvocation {
    let (program, arguments, has_arguments) = match command.split_once(' ') {
        Some((program, arguments)) => (program, arguments, true),
        None => (command, "", false),
    };
    let executable = executable_name(program);
    let Some(definition) = DEFINITIONS.iter().find(|definition| {
        definition
            .executables
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(executable))
    }) else {
        return ShellInvocation::Unsupported(UnsupportedShellInvocation::UnrecognizedInterpreter);
    };
    if platform != ShellArgumentPlatform::Unix && arguments.contains('\'') {
        return ShellInvocation::Unsupported(UnsupportedShellInvocation::UndeterminedArguments);
    }
    let arguments: Vec<String> = if has_arguments {
        split_arguments(arguments)
    } else {
        let defaults = match origin {
            ShellCommandOrigin::RunnerDefault => definition.implicit_arguments,
            ShellCommandOrigin::Selected => definition.default_arguments,
        };
        defaults
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect()
    };
    match read_arguments(definition, &arguments) {
        ArgumentOutcome::ScriptFile(settings) => ShellInvocation::ReadsRunBlockAsScriptFile {
            dialect: definition.dialect,
            startup: ShellStartup::from_invocation_settings(&settings),
        },
        ArgumentOutcome::OtherInput => {
            ShellInvocation::Unsupported(UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile)
        }
        ArgumentOutcome::Invalid => {
            ShellInvocation::Unsupported(UnsupportedShellInvocation::InvalidArguments)
        }
        ArgumentOutcome::Undetermined => {
            ShellInvocation::Unsupported(UnsupportedShellInvocation::UndeterminedArguments)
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
fn split_arguments(text: &str) -> Vec<String> {
    let characters: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        while matches!(characters.get(index), Some(' ' | '\t')) {
            index += 1;
        }
        if index == characters.len() {
            break;
        }
        let mut quoted = false;
        let mut value = String::new();
        while let Some(&character) = characters.get(index) {
            match character {
                '\\' => {
                    let mut backslashes = 0;
                    while characters.get(index) == Some(&'\\') {
                        index += 1;
                        backslashes += 1;
                    }
                    if characters.get(index) == Some(&'"') {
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
                    if quoted && characters.get(index + 1) == Some(&'"') {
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
        tokens.push(value);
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
    OtherInput,
    Invalid,
    Undetermined,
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
}

fn read_arguments(definition: &InterpreterDefinition, arguments: &[String]) -> ArgumentOutcome {
    let mut settings = Vec::new();
    let mut input = InputSource::ScriptFile;
    let mut short_option_seen = false;
    let mut ends_long_options = false;
    let mut index = 0;
    while let Some(argument) = arguments.get(index) {
        index += 1;
        if ends_long_options && (!argument.starts_with("--") || argument == "--") {
            return ArgumentOutcome::OtherInput;
        }
        if argument.contains(TEMPLATE_EXPRESSION_OPENER) {
            return ArgumentOutcome::Undetermined;
        }
        if argument == "--" {
            return positional_outcome(
                arguments.get(index).map(String::as_str) == Some(SCRIPT_PATH_PLACEHOLDER),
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
        let is_long = argument.starts_with("--");
        if is_long
            && short_option_seen
            && definition.long_option_order == LongOptionOrder::BeforeShortOptions
        {
            return ArgumentOutcome::Invalid;
        }
        if !is_long {
            short_option_seen = true;
        }
        let names: Vec<OptionName> = if is_long {
            vec![OptionName::Long(&argument[2..])]
        } else {
            argument[1..].chars().map(OptionName::Short).collect()
        };
        for name in names {
            let Some(option) = definition
                .options
                .iter()
                .find(|candidate| name.names(candidate))
            else {
                return unknown_option_outcome(definition);
            };
            match option.behavior {
                OptionBehavior::NoEffect => {}
                OptionBehavior::FixedSetOption(name) => settings.push(ShellOptionSetting {
                    group: ShellOptionGroup::Set,
                    name,
                    state: sign.state(),
                }),
                OptionBehavior::ChosenSetOption(choices)
                | OptionBehavior::ChosenShoptOption(choices) => {
                    let Some(value) = arguments.get(index) else {
                        return ArgumentOutcome::Invalid;
                    };
                    index += 1;
                    if value.contains(TEMPLATE_EXPRESSION_OPENER) {
                        return ArgumentOutcome::Undetermined;
                    }
                    let Some(&chosen) = choices.iter().find(|choice| **choice == value) else {
                        return unknown_option_outcome(definition);
                    };
                    let group = if matches!(option.behavior, OptionBehavior::ChosenShoptOption(_)) {
                        ShellOptionGroup::Shopt
                    } else {
                        ShellOptionGroup::Set
                    };
                    settings.push(ShellOptionSetting {
                        group,
                        name: chosen,
                        state: sign.state(),
                    });
                }
                OptionBehavior::ArgumentWithoutEffect => {
                    let Some(value) = arguments.get(index) else {
                        return ArgumentOutcome::Invalid;
                    };
                    index += 1;
                    if value.contains(TEMPLATE_EXPRESSION_OPENER) {
                        return ArgumentOutcome::Undetermined;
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
    ArgumentOutcome::OtherInput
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
}

fn unknown_option_outcome(definition: &InterpreterDefinition) -> ArgumentOutcome {
    match definition.unknown_options {
        UnknownOptionPolicy::Invalid => ArgumentOutcome::Invalid,
        UnknownOptionPolicy::Undetermined => ArgumentOutcome::Undetermined,
    }
}

fn positional_outcome(
    is_script_path: bool,
    input: InputSource,
    settings: Vec<ShellOptionSetting>,
) -> ArgumentOutcome {
    if is_script_path && input == InputSource::ScriptFile {
        ArgumentOutcome::ScriptFile(settings)
    } else {
        ArgumentOutcome::OtherInput
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn startup_of(command: &str, origin: ShellCommandOrigin) -> Option<Option<String>> {
        match analyze_shell_invocation(command, origin, ShellArgumentPlatform::Unix) {
            ShellInvocation::ReadsRunBlockAsScriptFile { startup, .. } => {
                Some(startup.command_line())
            }
            ShellInvocation::Unsupported(_) => None,
        }
    }

    fn selected_startup(command: &str) -> Option<Option<String>> {
        startup_of(command, ShellCommandOrigin::Selected)
    }

    fn unsupported(command: &str, platform: ShellArgumentPlatform) -> UnsupportedShellInvocation {
        match analyze_shell_invocation(command, ShellCommandOrigin::Selected, platform) {
            ShellInvocation::Unsupported(reason) => reason,
            ShellInvocation::ReadsRunBlockAsScriptFile { .. } => {
                panic!("{command} was analyzable")
            }
        }
    }

    #[test]
    fn the_runner_argument_defaults_decide_the_startup_options() {
        assert_eq!(
            startup_of("bash", ShellCommandOrigin::Selected),
            Some(Some("set -e -o pipefail".to_owned()))
        );
        assert_eq!(
            startup_of("bash", ShellCommandOrigin::RunnerDefault),
            Some(Some("set -e".to_owned()))
        );
        assert_eq!(
            startup_of("sh", ShellCommandOrigin::Selected),
            Some(Some("set -e".to_owned()))
        );
        assert_eq!(
            startup_of("sh", ShellCommandOrigin::RunnerDefault),
            Some(Some("set -e".to_owned()))
        );
    }

    #[test]
    fn dialects_follow_the_executable_name_without_case_directories_or_extension() {
        let dialect_of = |command: &str| match analyze_shell_invocation(
            command,
            ShellCommandOrigin::Selected,
            ShellArgumentPlatform::Unix,
        ) {
            ShellInvocation::ReadsRunBlockAsScriptFile { dialect, .. } => Some(dialect),
            ShellInvocation::Unsupported(_) => None,
        };
        assert_eq!(dialect_of("BASH"), Some(ShellDialect::Bash));
        assert_eq!(dialect_of("/usr/bin/bash {0}"), Some(ShellDialect::Bash));
        assert_eq!(
            dialect_of("C:\\Git\\bin\\bash.exe {0}"),
            Some(ShellDialect::Bash)
        );
        assert_eq!(dialect_of("SH"), Some(ShellDialect::Sh));
        assert_eq!(dialect_of("/bin/sh/"), Some(ShellDialect::Sh));
        assert_eq!(dialect_of("pwsh"), None);
        assert_eq!(dialect_of("dash {0}"), None);
        assert_eq!(
            unsupported("python {0}", ShellArgumentPlatform::Unix),
            UnsupportedShellInvocation::UnrecognizedInterpreter
        );
    }

    #[test]
    fn explicit_arguments_replace_the_defaults() {
        assert_eq!(selected_startup("bash {0}"), Some(None));
        assert_eq!(selected_startup("sh {0}"), Some(None));
        assert_eq!(
            selected_startup("bash --noprofile --norc -eo pipefail {0}"),
            Some(Some("set -e -o pipefail".to_owned()))
        );
        assert_eq!(
            selected_startup("bash -e {0}"),
            Some(Some("set -e".to_owned()))
        );
        assert_eq!(
            selected_startup("sh -eu {0}"),
            Some(Some("set -eu".to_owned()))
        );
        assert_eq!(selected_startup("bash -- {0}"), Some(None));
        assert_eq!(
            selected_startup("bash -e -- {0}"),
            Some(Some("set -e".to_owned()))
        );
        assert_eq!(selected_startup("bash -i -l -r -D {0}"), Some(None));
        assert_eq!(
            selected_startup("bash --posix {0}"),
            Some(Some("set -o posix".to_owned()))
        );
        assert_eq!(selected_startup("bash --rcfile x.rc {0}"), Some(None));
    }

    #[test]
    fn startup_options_follow_bash_initial_state() {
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
            assert_eq!(
                selected_startup(command),
                Some(expected.map(str::to_owned)),
                "{command}"
            );
        }
    }

    #[test]
    fn bash_rejects_what_the_real_bash_rejects() {
        use UnsupportedShellInvocation::{InvalidArguments, RunBlockIsNotReadAsScriptFile};
        let unix = ShellArgumentPlatform::Unix;
        for command in [
            "bash -euo -pipefail {0}",
            "bash -o 'pipefail' {0}",
            "bash -o future-option {0}",
            "bash -O definitely_not_a_shopt {0}",
            "bash --help --invalid-after-help {0}",
            "bash -e --noprofile {0}",
            "bash --bogus {0}",
            "bash -z {0}",
            "bash -e -o",
            "bash -e -O",
            "bash --rcfile",
            "bash +z {0}",
        ] {
            assert_eq!(unsupported(command, unix), InvalidArguments, "{command}");
        }
        for command in [
            "bash --help -z {0}",
            "bash --version {0}",
            "bash --help --norc {0}",
            "bash -e",
            "bash ",
            "bash -c {0}",
            "bash -s {0}",
            "bash script.sh {0}",
            "bash -- script.sh",
            "bash -e 'x' {0}",
        ] {
            assert_eq!(
                unsupported(command, unix),
                RunBlockIsNotReadAsScriptFile,
                "{command}"
            );
        }
    }

    #[test]
    fn input_options_with_a_plus_sign_do_not_change_the_input() {
        assert_eq!(selected_startup("bash +c {0}"), Some(None));
        assert_eq!(selected_startup("bash +s {0}"), Some(None));
        assert_eq!(selected_startup("bash -e +s -s {0}"), None);
    }

    #[test]
    fn unresolved_expressions_and_unknown_posix_options_leave_the_arguments_undetermined() {
        use UnsupportedShellInvocation::{InvalidArguments, UndeterminedArguments};
        let unix = ShellArgumentPlatform::Unix;
        for command in [
            "bash ${{ vars.FLAGS }} {0}",
            "bash -o ${{ vars.OPTION }} {0}",
            "bash -O ${{ vars.OPTION }} {0}",
            "bash --rcfile ${{ vars.RC }} {0}",
            "sh --posix {0}",
            "sh -z {0}",
            "sh -o pipefail {0}",
        ] {
            assert_eq!(
                unsupported(command, unix),
                UndeterminedArguments,
                "{command}"
            );
        }
        assert_eq!(unsupported("sh -o", unix), InvalidArguments);
        assert_eq!(
            unsupported(
                "bash -e 'x' {0}",
                ShellArgumentPlatform::WindowsOrUndetermined
            ),
            UndeterminedArguments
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
    fn arguments_split_like_the_runner_on_unix() {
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
            assert_eq!(split_arguments(text), expected, "{text}");
        }
    }
}
