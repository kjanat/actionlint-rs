use std::fmt;

use actionlint_diagnostics::CloseSpelling;
use actionlint_diagnostics::single_close_spelling;

use crate::step_shells::shell_command_options::ShellOptionGroup;
use crate::step_shells::shell_command_options::ShellOptionSetting;
use crate::step_shells::shell_command_options::ShellOptionState;
use crate::step_shells::shell_dialect::ShellDialect;
use crate::step_shells::shell_invocation::BASH_SET_OPTION_NAMES;
use crate::step_shells::shell_invocation::BASH_SHOPT_OPTION_NAMES;
use crate::step_shells::shell_invocation::POSIX_SET_OPTION_NAMES;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScriptLanguage(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidScriptLanguage {
    Empty,
    UnexpectedCharacter(char),
}

impl fmt::Display for InvalidScriptLanguage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("a script language name is empty"),
            Self::UnexpectedCharacter(character) => write!(
                formatter,
                "a script language name holds U+{:04X}",
                u32::from(*character)
            ),
        }
    }
}

const BASH: &str = "bash";

const SH: &str = "sh";

impl ScriptLanguage {
    pub fn new(name: &str) -> Result<Self, InvalidScriptLanguage> {
        let mut characters = name.chars();
        let first = characters.next().ok_or(InvalidScriptLanguage::Empty)?;
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return Err(InvalidScriptLanguage::UnexpectedCharacter(first));
        }
        if let Some(unexpected) = characters.find(|character| {
            !(character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '+' | '#' | '.' | '_' | '-'))
        }) {
            return Err(InvalidScriptLanguage::UnexpectedCharacter(unexpected));
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn sh_family_dialect(&self) -> Option<ShellDialect> {
        match self.0.as_str() {
            BASH => Some(ShellDialect::Bash),
            SH => Some(ShellDialect::Sh),
            _ => None,
        }
    }
}

impl fmt::Display for ScriptLanguage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The runner knows the arguments of these shells by their name without case, and runs every other
/// program as a custom shell.
///
/// - [`ScriptHandlerHelpers.cs`, lines 13 to 20][shell-names]
///
/// [shell-names]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L13-L20
pub const BUILTIN_SHELL_LANGUAGES: [&str; 6] = ["cmd", "pwsh", "powershell", BASH, SH, "python"];

/// The program of a shell is the text before its first space.
///
/// - [`ScriptHandlerHelpers.cs`, line 72][program-split]
///
/// [program-split]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandlerHelpers.cs#L72
fn shell_program(command_line: &str) -> &str {
    command_line
        .split_once(' ')
        .map_or(command_line, |(program, _)| program)
}

pub fn normalized_shell_command(command_line: &str) -> String {
    command_line
        .split_ascii_whitespace()
        .collect::<Vec<&str>>()
        .join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomShell {
    command: String,
    language: ScriptLanguage,
    shell_command_options: Vec<ShellOptionSetting>,
}

impl CustomShell {
    pub fn new(command: &str, language: ScriptLanguage) -> Self {
        Self {
            command: normalized_shell_command(command),
            language,
            shell_command_options: Vec::new(),
        }
    }

    pub fn with_shell_command_options(
        self,
        shell_command_options: Vec<ShellOptionSetting>,
    ) -> Self {
        Self {
            shell_command_options,
            ..self
        }
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn language(&self) -> &ScriptLanguage {
        &self.language
    }

    pub fn shell_command_options(&self) -> &[ShellOptionSetting] {
        &self.shell_command_options
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CustomShells {
    shells: Vec<CustomShell>,
}

impl CustomShells {
    pub fn new(shells: Vec<CustomShell>) -> Self {
        Self { shells }
    }

    pub fn shells(&self) -> &[CustomShell] {
        &self.shells
    }

    pub fn shell_for(&self, command_line: &str) -> Option<&CustomShell> {
        let command = normalized_shell_command(command_line);
        self.shells
            .iter()
            .rev()
            .find(|shell| shell.command == command)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellLanguage<'shells> {
    BuiltinShell(ScriptLanguage),
    CustomShell(&'shells CustomShell),
    UnknownCustomShell,
}

pub fn shell_language<'shells>(
    command_line: &str,
    shells: &'shells CustomShells,
) -> ShellLanguage<'shells> {
    if let Some(shell) = shells.shell_for(command_line) {
        return ShellLanguage::CustomShell(shell);
    }
    let program = shell_program(command_line);
    BUILTIN_SHELL_LANGUAGES
        .into_iter()
        .find(|language| language.eq_ignore_ascii_case(program))
        .map_or(ShellLanguage::UnknownCustomShell, |language| {
            ShellLanguage::BuiltinShell(ScriptLanguage(language.to_owned()))
        })
}

/// The program is a built-in shell name written in another case, such as `BASH` in `BASH -e {0}`.
pub fn program_is_a_built_in_shell_name_in_another_case(command_line: &str) -> bool {
    let program = shell_program(command_line);
    BUILTIN_SHELL_LANGUAGES
        .into_iter()
        .any(|name| name.eq_ignore_ascii_case(program) && name != program)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellCommandOptionProblem {
    LanguageWithoutShellCommandOptions,
    UnknownOption {
        closest: Option<CloseSpelling<'static>>,
    },
}

pub const LANGUAGES_WITH_SHELL_COMMAND_OPTIONS: [&str; 2] = [BASH, SH];

pub fn shell_command_option(
    language: &ScriptLanguage,
    name: &str,
) -> Result<ShellOptionSetting, ShellCommandOptionProblem> {
    let (set_options, shopt_options): (&[&'static str], &[&'static str]) =
        match language.sh_family_dialect() {
            Some(ShellDialect::Bash) => (BASH_SET_OPTION_NAMES, BASH_SHOPT_OPTION_NAMES),
            Some(ShellDialect::Sh) => (POSIX_SET_OPTION_NAMES, &[]),
            None => return Err(ShellCommandOptionProblem::LanguageWithoutShellCommandOptions),
        };
    let enabled = |group, name| ShellOptionSetting {
        group,
        name,
        state: ShellOptionState::Enabled,
    };
    if let Some(found) = set_options.iter().find(|option| **option == name) {
        return Ok(enabled(ShellOptionGroup::Set, found));
    }
    if let Some(found) = shopt_options.iter().find(|option| **option == name) {
        return Ok(enabled(ShellOptionGroup::Shopt, found));
    }
    Err(ShellCommandOptionProblem::UnknownOption {
        closest: single_close_spelling(name, set_options.iter().chain(shopt_options).copied()),
    })
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::SpellingDifference;

    use super::*;

    fn language(name: &str) -> ScriptLanguage {
        ScriptLanguage::new(name).unwrap()
    }

    #[test]
    fn a_script_language_name_is_lower_case_and_starts_with_a_letter_or_digit() {
        let verdicts: Vec<(&str, Result<&str, InvalidScriptLanguage>)> = [
            "bash",
            "c++",
            "f#",
            "rust-script",
            "2d",
            "",
            "Bash",
            "-x",
            "py thon",
        ]
        .into_iter()
        .map(|name| (name, ScriptLanguage::new(name).map(|_| name)))
        .collect();
        similar_asserts::assert_eq!(
            actual: verdicts,
            expected: [
                ("bash", Ok("bash")),
                ("c++", Ok("c++")),
                ("f#", Ok("f#")),
                ("rust-script", Ok("rust-script")),
                ("2d", Ok("2d")),
                ("", Err(InvalidScriptLanguage::Empty)),
                ("Bash", Err(InvalidScriptLanguage::UnexpectedCharacter('B'))),
                ("-x", Err(InvalidScriptLanguage::UnexpectedCharacter('-'))),
                ("py thon", Err(InvalidScriptLanguage::UnexpectedCharacter(' '))),
            ]
        );
    }

    #[test]
    fn a_program_the_runner_knows_by_name_gives_the_language_and_any_other_program_is_unknown() {
        let shells = CustomShells::default();
        let languages: Vec<(&str, ShellLanguage<'_>)> = [
            "bash",
            "BASH",
            "bash -e {0}",
            "sh",
            "pwsh",
            "PowerShell -command \". '{0}'\"",
            "python",
            "cmd",
            "/usr/bin/bash {0}",
            "nix develop -c bash {0}",
            "python3 {0}",
            "bash\t-e {0}",
        ]
        .into_iter()
        .map(|command| (command, shell_language(command, &shells)))
        .collect();
        similar_asserts::assert_eq!(
            actual: languages,
            expected: [
                ("bash", ShellLanguage::BuiltinShell(language("bash"))),
                ("BASH", ShellLanguage::BuiltinShell(language("bash"))),
                ("bash -e {0}", ShellLanguage::BuiltinShell(language("bash"))),
                ("sh", ShellLanguage::BuiltinShell(language("sh"))),
                ("pwsh", ShellLanguage::BuiltinShell(language("pwsh"))),
                ("PowerShell -command \". '{0}'\"", ShellLanguage::BuiltinShell(language("powershell"))),
                ("python", ShellLanguage::BuiltinShell(language("python"))),
                ("cmd", ShellLanguage::BuiltinShell(language("cmd"))),
                ("/usr/bin/bash {0}", ShellLanguage::UnknownCustomShell),
                ("nix develop -c bash {0}", ShellLanguage::UnknownCustomShell),
                ("python3 {0}", ShellLanguage::UnknownCustomShell),
                ("bash\t-e {0}", ShellLanguage::UnknownCustomShell),
            ]
        );
    }

    #[test]
    fn a_program_that_is_a_built_in_shell_name_in_another_case_counts_with_and_without_arguments() {
        let in_another_case: Vec<&str> = [
            "bash",
            "BASH",
            "Pwsh",
            "bash -E {0}",
            "BASH -e {0}",
            "Bash --noprofile {0}",
            "env BASH {0}",
            "/usr/bin/BASH {0}",
            "BASH5 {0}",
            "DASH",
            "",
        ]
        .into_iter()
        .filter(|command_line| program_is_a_built_in_shell_name_in_another_case(command_line))
        .collect();
        similar_asserts::assert_eq!(
            actual: in_another_case,
            expected: ["BASH", "Pwsh", "BASH -e {0}", "Bash --noprofile {0}"]
        );
    }

    #[test]
    fn the_shells_table_names_a_command_after_whitespace_normalisation_and_its_later_entry_wins() {
        let nix = CustomShell::new("nix  develop -c bash {0}", language("bash"));
        let python = CustomShell::new("python {0}", language("python3"));
        let later_nix = CustomShell::new("nix develop -c bash {0}", language("sh"));
        let shells = CustomShells::new(vec![nix, python.clone(), later_nix.clone()]);
        let found: Vec<(&str, ShellLanguage<'_>)> = [
            " nix develop\t-c  bash {0} ",
            "python {0}",
            "python",
            "Nix develop -c bash {0}",
        ]
        .into_iter()
        .map(|command| (command, shell_language(command, &shells)))
        .collect();
        similar_asserts::assert_eq!(
            actual: found,
            expected: [
                (" nix develop\t-c  bash {0} ", ShellLanguage::CustomShell(&later_nix)),
                ("python {0}", ShellLanguage::CustomShell(&python)),
                ("python", ShellLanguage::BuiltinShell(language("python"))),
                ("Nix develop -c bash {0}", ShellLanguage::UnknownCustomShell),
            ]
        );
        similar_asserts::assert_eq!(actual: later_nix.command(), expected: "nix develop -c bash {0}");
    }

    #[test]
    fn bash_and_sh_have_shell_options_and_other_languages_have_none() {
        let set = |name| ShellOptionSetting {
            group: ShellOptionGroup::Set,
            name,
            state: ShellOptionState::Enabled,
        };
        similar_asserts::assert_eq!(
            actual: [
                shell_command_option(&language("bash"), "errexit"),
                shell_command_option(&language("bash"), "extglob"),
                shell_command_option(&language("sh"), "nounset"),
                shell_command_option(&language("sh"), "pipefail"),
                shell_command_option(&language("bash"), "errexti"),
                shell_command_option(&language("rust"), "errexit"),
            ],
            expected: [
                Ok(set("errexit")),
                Ok(ShellOptionSetting {
                    group: ShellOptionGroup::Shopt,
                    name: "extglob",
                    state: ShellOptionState::Enabled,
                }),
                Ok(set("nounset")),
                Err(ShellCommandOptionProblem::UnknownOption { closest: None }),
                Err(ShellCommandOptionProblem::UnknownOption {
                    closest: Some(CloseSpelling {
                        candidate: "errexit",
                        difference: SpellingDifference::FewEdits,
                    }),
                }),
                Err(ShellCommandOptionProblem::LanguageWithoutShellCommandOptions),
            ]
        );
        similar_asserts::assert_eq!(
            actual: [
                language("bash").sh_family_dialect(),
                language("sh").sh_family_dialect(),
                language("zsh").sh_family_dialect(),
            ],
            expected: [Some(ShellDialect::Bash), Some(ShellDialect::Sh), None]
        );
    }
}
