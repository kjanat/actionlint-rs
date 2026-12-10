#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellOptionGroup {
    Set,
    Shopt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellOptionState {
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShellOptionSetting {
    pub group: ShellOptionGroup,
    pub name: &'static str,
    pub state: ShellOptionState,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellStartup {
    settings: Vec<ShellOptionSetting>,
}

const DISABLED_AT_BASH_START: &[&str] = &[
    "allexport",
    "errexit",
    "history",
    "ignoreeof",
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
    "verbose",
    "xtrace",
];

const SET_OPTIONS_WITH_SHORT_FLAGS: &[(&str, char)] = &[
    ("allexport", 'a'),
    ("notify", 'b'),
    ("braceexpand", 'B'),
    ("noclobber", 'C'),
    ("errexit", 'e'),
    ("errtrace", 'E'),
    ("noglob", 'f'),
    ("hashall", 'h'),
    ("histexpand", 'H'),
    ("keyword", 'k'),
    ("monitor", 'm'),
    ("noexec", 'n'),
    ("privileged", 'p'),
    ("onecmd", 't'),
    ("functrace", 'T'),
    ("nounset", 'u'),
    ("verbose", 'v'),
    ("xtrace", 'x'),
    ("physical", 'P'),
];

const SETTINGS_WITH_SEQUENCE_EFFECTS: &[&str] = &["posix", "emacs", "vi", "privileged"];
const EDITING_MODES: &[&str] = &["emacs", "vi"];

impl ShellStartup {
    /// The reduction to initial settings follows `initialSettings` in the Go implementation.
    ///
    /// - [`bash.go`, line 85][initial-settings]
    ///
    /// [initial-settings]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/commands/bash.go#L85
    pub fn from_invocation_settings(settings: &[ShellOptionSetting]) -> Self {
        let is_set_option = |setting: &ShellOptionSetting| setting.group == ShellOptionGroup::Set;
        let is_independent = |setting: &ShellOptionSetting| {
            is_set_option(setting) && !SETTINGS_WITH_SEQUENCE_EFFECTS.contains(&setting.name)
        };
        let is_editing_mode = |setting: &ShellOptionSetting| {
            is_set_option(setting) && EDITING_MODES.contains(&setting.name)
        };
        let last_editing_mode = settings.iter().rposition(is_editing_mode);
        let initial = settings
            .iter()
            .enumerate()
            .filter(|(index, setting)| {
                if is_editing_mode(setting) {
                    return Some(*index) == last_editing_mode
                        && setting.state == ShellOptionState::Enabled;
                }
                if !is_independent(setting) {
                    return true;
                }
                let is_last_for_name = settings
                    .iter()
                    .rposition(|other| is_independent(other) && other.name == setting.name)
                    == Some(*index);
                let is_default = setting.state == ShellOptionState::Disabled
                    && DISABLED_AT_BASH_START.contains(&setting.name);
                is_last_for_name && !is_default
            })
            .map(|(_, setting)| *setting)
            .collect();
        Self { settings: initial }
    }

    pub fn settings(&self) -> &[ShellOptionSetting] {
        &self.settings
    }

    /// The rendering follows `BashSetup` in the Go implementation.
    ///
    /// - [`bash.go`, line 41][bash-setup]
    ///
    /// [bash-setup]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/commands/bash.go#L41
    pub fn command_line(&self) -> Option<String> {
        let mut commands: Vec<String> = Vec::new();
        let mut index = 0;
        while let Some(setting) = self.settings.get(index) {
            match setting.group {
                ShellOptionGroup::Shopt => {
                    let flag = match setting.state {
                        ShellOptionState::Enabled => "-s",
                        ShellOptionState::Disabled => "-u",
                    };
                    commands.push(format!("shopt {flag} {}", setting.name));
                    index += 1;
                }
                ShellOptionGroup::Set => {
                    let sign = match setting.state {
                        ShellOptionState::Enabled => '-',
                        ShellOptionState::Disabled => '+',
                    };
                    let mut flags = String::new();
                    let mut named: Vec<String> = Vec::new();
                    while let Some(option) = self.settings.get(index).filter(|option| {
                        option.group == ShellOptionGroup::Set && option.state == setting.state
                    }) {
                        let short_flag = SET_OPTIONS_WITH_SHORT_FLAGS
                            .iter()
                            .find(|(name, _)| *name == option.name)
                            .map(|(_, flag)| *flag);
                        match short_flag {
                            Some(flag) if named.is_empty() => flags.push(flag),
                            _ => {
                                named.push(format!("{sign}o"));
                                named.push(option.name.to_owned());
                            }
                        }
                        index += 1;
                    }
                    let mut arguments: Vec<String> = Vec::new();
                    if !flags.is_empty() {
                        arguments.push(format!("{sign}{flags}"));
                    }
                    arguments.extend(named);
                    commands.push(format!("set {}", arguments.join(" ")));
                }
            }
        }
        if commands.is_empty() {
            None
        } else {
            Some(commands.join("; "))
        }
    }
}

pub fn is_shell_variable_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_options_render_on_one_line() {
        let startup = ShellStartup::from_invocation_settings(&[
            ShellOptionSetting {
                group: ShellOptionGroup::Set,
                name: "errexit",
                state: ShellOptionState::Enabled,
            },
            ShellOptionSetting {
                group: ShellOptionGroup::Set,
                name: "pipefail",
                state: ShellOptionState::Enabled,
            },
        ]);
        similar_asserts::assert_eq!(
            actual: startup.command_line().as_deref(),
            expected: Some("set -e -o pipefail")
        );
    }

    #[test]
    fn an_empty_startup_has_no_command_line() {
        similar_asserts::assert_eq!(actual: ShellStartup::default().command_line(), expected: None);
    }

    #[test]
    fn shell_variable_names_start_with_a_letter_or_underscore_and_hold_word_characters() {
        let names: Vec<(&str, bool)> = ["ok", "_under_score9", "1bad", "bad=value", "", "ünicode"]
            .into_iter()
            .map(|name| (name, is_shell_variable_name(name)))
            .collect();
        similar_asserts::assert_eq!(
            actual: names,
            expected: [
                ("ok", true),
                ("_under_score9", true),
                ("1bad", false),
                ("bad=value", false),
                ("", false),
                ("ünicode", false),
            ]
        );
    }
}
