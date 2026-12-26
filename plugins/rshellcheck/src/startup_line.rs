use actionlint_plugin_sdk::types::ShellOption;
use actionlint_plugin_sdk::types::ShellOptionGroup;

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

/// The line follows `BashSetup` and `EnvironmentStartup` in the Go implementation.
///
/// - `BashSetup`: [`bash.go`, line 41][bash-setup]
/// - `EnvironmentStartup`: [`environment.go`, line 12][environment-startup]
///
/// [bash-setup]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/commands/bash.go#L41
/// [environment-startup]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/externallinters/preparation/shell/environment.go#L12
pub(crate) fn startup_line(options: &[ShellOption], exported_names: &[String]) -> Option<String> {
    let mut commands: Vec<String> = Vec::new();
    let mut index = 0;
    while let Some(option) = options.get(index) {
        match option.group {
            ShellOptionGroup::Shopt => {
                let flag = if option.enabled { "-s" } else { "-u" };
                commands.push(format!("shopt {flag} {}", option.name));
                index += 1;
            }
            ShellOptionGroup::Set => {
                let sign = if option.enabled { '-' } else { '+' };
                let mut flags = String::new();
                let mut named: Vec<String> = Vec::new();
                while let Some(next) = options.get(index).filter(|next| {
                    next.group == ShellOptionGroup::Set && next.enabled == option.enabled
                }) {
                    let short_flag = SET_OPTIONS_WITH_SHORT_FLAGS
                        .iter()
                        .find(|(name, _)| *name == next.name)
                        .map(|(_, flag)| *flag);
                    match short_flag {
                        Some(flag) if named.is_empty() => flags.push(flag),
                        _ => {
                            named.push(format!("{sign}o"));
                            named.push(next.name.clone());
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
    if !exported_names.is_empty() {
        commands.push(format!("export {}", exported_names.join(" ")));
    }
    if commands.is_empty() {
        None
    } else {
        Some(commands.join("; "))
    }
}

pub(crate) fn exported_names(names: &[String]) -> Vec<String> {
    let mut exported: Vec<String> = Vec::new();
    for name in names {
        if is_shell_variable_name(name) && !exported.contains(name) {
            exported.push(name.clone());
        }
    }
    exported
}

fn is_shell_variable_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn option(group: ShellOptionGroup, name: &str, enabled: bool) -> ShellOption {
        ShellOption {
            group,
            name: name.to_owned(),
            enabled,
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn set_options_join_short_flags_and_name_the_others_and_shopt_options_stand_alone() {
        let options = [
            option(ShellOptionGroup::Set, "errexit", true),
            option(ShellOptionGroup::Set, "nounset", true),
            option(ShellOptionGroup::Set, "pipefail", true),
            option(ShellOptionGroup::Set, "xtrace", true),
            option(ShellOptionGroup::Set, "braceexpand", false),
            option(ShellOptionGroup::Shopt, "extglob", true),
            option(ShellOptionGroup::Shopt, "nullglob", false),
        ];
        similar_asserts::assert_eq!(
            actual: startup_line(&options, &[]).as_deref(),
            expected: Some(
                "set -eu -o pipefail -o xtrace; set +B; shopt -s extglob; shopt -u nullglob"
            )
        );
    }

    #[test]
    fn exported_names_follow_the_options_on_one_line() {
        similar_asserts::assert_eq!(
            actual: startup_line(&[], &names(&["lowercase", "UPPERCASE", "miXedCase"])).as_deref(),
            expected: Some("export lowercase UPPERCASE miXedCase")
        );
        similar_asserts::assert_eq!(
            actual: startup_line(
                &[
                    option(ShellOptionGroup::Set, "errexit", true),
                    option(ShellOptionGroup::Set, "pipefail", true),
                ],
                &names(&["DECLARED"])
            )
            .as_deref(),
            expected: Some("set -e -o pipefail; export DECLARED")
        );
        similar_asserts::assert_eq!(actual: startup_line(&[], &[]), expected: None);
    }

    #[test]
    fn names_that_are_not_shell_variable_names_or_repeat_are_not_exported() {
        similar_asserts::assert_eq!(
            actual: exported_names(&names(&[
                "ok",
                "bad; command",
                indoc! {r#"
                    bad
                    command"#},
                "1bad",
                "bad=value",
                "",
                "ok",
                "_under_score9",
                "ünicode",
            ])),
            expected: ["ok", "_under_score9"]
        );
    }
}
