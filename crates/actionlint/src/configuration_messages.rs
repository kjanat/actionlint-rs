use actionlint_builtin_rules::{filter_pattern_problem_message, yaml_syntax_problem_wording};
use actionlint_configuration::{
    ConfigurationProblemKind, ExpectedValue, JsonKind, JsonShapeProblem,
    LocalActionDirectoryDefect, RunnerSnapshotPart, RunnerSnapshotProblem,
    RunnerSupportPolicyDefect, UnsupportedSettingReason,
};
use actionlint_diagnostic::DiagnosticWording;
use actionlint_glob_matching::RunnerLabelPatternProblem;
use actionlint_project_model::step_shells::InvalidScriptLanguage;

fn runner_label_pattern_problem(problem: RunnerLabelPatternProblem) -> &'static str {
    match problem {
        RunnerLabelPatternProblem::TrailingBackslash => {
            "it ends in a backslash that escapes nothing"
        }
        RunnerLabelPatternProblem::UnterminatedCharacterClass => {
            "a character class opened with [ has no closing ]"
        }
        RunnerLabelPatternProblem::EmptyCharacterClass => "a character class lists no character",
        RunnerLabelPatternProblem::MalformedCharacterRange => {
            "a character class holds an unescaped - or ] outside a range of two characters"
        }
    }
}

fn local_action_directory_defect(defect: LocalActionDirectoryDefect) -> &'static str {
    match defect {
        LocalActionDirectoryDefect::MissingPrefix => "it must start with ./ or $/",
        LocalActionDirectoryDefect::NotLiteral => {
            "it must be a literal repository path without a backslash, a colon, a control character or ${{"
        }
        LocalActionDirectoryDefect::EscapesRepository => "it leads outside the repository",
    }
}

fn expected_description(expected: ExpectedValue) -> &'static str {
    match expected {
        ExpectedValue::Mapping => "a mapping",
        ExpectedValue::List => "a list",
        ExpectedValue::Text => "a string",
        ExpectedValue::Boolean => "a boolean",
        ExpectedValue::TextOrMapping => "a string or a mapping",
        ExpectedValue::TextOrNull => "a string or null",
        ExpectedValue::Number => "a number",
        ExpectedValue::RuleLevel => {
            "a rule level: default, off, on, info, warn, error, true, false or null"
        }
    }
}

fn character_name(character: char) -> String {
    if character.is_ascii_graphic() {
        format!("\"{character}\"")
    } else {
        format!("U+{:04X}", u32::from(character))
    }
}

/// The characters of `text` that a reader cannot see or tell apart, by code point, such as
/// `U+200B` in `erre\u{200B}xit`.
fn unusual_characters(text: &str) -> Vec<String> {
    let mut named: Vec<String> = Vec::new();
    for character in text.chars().filter(|character| {
        !(character.is_ascii_graphic() || *character == ' ' || character.is_alphanumeric())
    }) {
        let name = format!("U+{:04X}", u32::from(character));
        if !named.contains(&name) {
            named.push(name);
        }
    }
    named
}

fn quoted_choices(choices: &[&str]) -> String {
    choices
        .iter()
        .map(|choice| format!("\"{choice}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn configuration_problem_wording(kind: &ConfigurationProblemKind) -> DiagnosticWording {
    let statement = DiagnosticWording::stating(configuration_problem_statement(kind));
    match configuration_problem_help(kind) {
        Some(help) => statement.with_help(help),
        None => statement,
    }
}

fn configuration_problem_help(kind: &ConfigurationProblemKind) -> Option<String> {
    match kind {
        ConfigurationProblemKind::InvalidYamlSyntax(problem) => {
            yaml_syntax_problem_wording(problem)
                .help()
                .map(str::to_owned)
        }
        ConfigurationProblemKind::MoreThanOneYamlDocument => {
            Some("keep the settings in one document".to_owned())
        }
        ConfigurationProblemKind::DuplicateKey { .. } => Some("keep one".to_owned()),
        ConfigurationProblemKind::UnsupportedSetting {
            reason: UnsupportedSettingReason::RuleGroupsNotImplemented,
            ..
        } => Some("set the level of each rule".to_owned()),
        ConfigurationProblemKind::IgnoreWithoutLocationSelector { .. } => {
            Some("name at least one, or disable the rule".to_owned())
        }
        ConfigurationProblemKind::UnknownRule {
            closest: Some(closest),
            ..
        } => Some(format!("write \"{closest}\" instead")),
        ConfigurationProblemKind::DuplicateLocalActionDirectory { .. } => {
            Some("keep one mapping".to_owned())
        }
        ConfigurationProblemKind::TimeoutMinimumAboveMaximum { .. } => {
            Some("lower min-minutes or raise max-minutes".to_owned())
        }
        ConfigurationProblemKind::InvalidScriptLanguage { .. } => Some(
            "write lower-case letters, digits, \"+\", \"#\", \".\", \"_\" or \"-\", starting with a letter or a digit"
                .to_owned(),
        ),
        ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions { .. } => {
            Some("remove the options".to_owned())
        }
        ConfigurationProblemKind::UnknownShellOption {
            closest: Some(closest),
            ..
        } => Some(format!("write \"{closest}\" instead")),
        ConfigurationProblemKind::DuplicateShellCommand { .. } => {
            Some("keep one entry".to_owned())
        }
        ConfigurationProblemKind::CodeSettingOfADisabledRule { rule, .. } => {
            Some(format!("set \"{rule}\" to \"on\" as well"))
        }
        ConfigurationProblemKind::InvalidJsonSyntax { .. }
        | ConfigurationProblemKind::InvalidTomlSyntax { .. }
        | ConfigurationProblemKind::UnresolvableYamlAlias { .. }
        | ConfigurationProblemKind::TruncatedYamlTree
        | ConfigurationProblemKind::KeyIsNotText { .. }
        | ConfigurationProblemKind::UnknownKey { .. }
        | ConfigurationProblemKind::UnsupportedSetting { .. }
        | ConfigurationProblemKind::UnexpectedValueType { .. }
        | ConfigurationProblemKind::UnknownChoice { .. }
        | ConfigurationProblemKind::MissingRequiredKey { .. }
        | ConfigurationProblemKind::EmptyText { .. }
        | ConfigurationProblemKind::EmptyList { .. }
        | ConfigurationProblemKind::InvalidFilePattern { .. }
        | ConfigurationProblemKind::InvalidDuration { .. }
        | ConfigurationProblemKind::UnknownRule { .. }
        | ConfigurationProblemKind::UnknownRuleCode { .. }
        | ConfigurationProblemKind::InvalidRunnerLabelPattern { .. }
        | ConfigurationProblemKind::InvalidLocalActionDirectory { .. }
        | ConfigurationProblemKind::InvalidTimeoutMinutes { .. }
        | ConfigurationProblemKind::InvalidPositiveWholeNumber { .. }
        | ConfigurationProblemKind::InvalidServerVersion { .. }
        | ConfigurationProblemKind::InvalidDayCount { .. }
        | ConfigurationProblemKind::UnknownShellOption { .. } => None,
        ConfigurationProblemKind::DuplicateLifecyclePolicy { .. } => {
            Some("give each policy its own id".to_owned())
        }
        ConfigurationProblemKind::NotExactlyOneKey { keys, .. } => Some(format!(
            "keep one of {}",
            keys.iter()
                .map(|key| format!("\"{key}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn configuration_problem_statement(kind: &ConfigurationProblemKind) -> String {
    match kind {
        ConfigurationProblemKind::InvalidYamlSyntax(problem) => format!(
            "the configuration is invalid YAML: {}",
            yaml_syntax_problem_wording(problem).statement()
        ),
        ConfigurationProblemKind::InvalidJsonSyntax { detail } => {
            format!("the configuration is invalid JSON: {detail}")
        }
        ConfigurationProblemKind::InvalidTomlSyntax { detail } => {
            format!("the configuration is invalid TOML: {detail}")
        }
        ConfigurationProblemKind::MoreThanOneYamlDocument => {
            "the configuration holds a second YAML document".to_owned()
        }
        ConfigurationProblemKind::UnresolvableYamlAlias { name } => {
            format!("alias \"*{name}\" names no anchor defined before it, so its value is unknown")
        }
        ConfigurationProblemKind::TruncatedYamlTree => {
            "the configuration nests deeper or holds more nodes than the YAML parser reads"
                .to_owned()
        }
        ConfigurationProblemKind::KeyIsNotText { found } => {
            format!("a configuration key must be a string, and this key is {found}")
        }
        ConfigurationProblemKind::DuplicateKey { key } => {
            format!("key \"{key}\" appears twice in this mapping")
        }
        ConfigurationProblemKind::UnknownKey { path } => {
            format!("setting \"{path}\" is not a configuration setting")
        }
        ConfigurationProblemKind::UnsupportedSetting { path, reason } => match reason {
            UnsupportedSettingReason::NotImplemented => format!(
                "setting \"{path}\" belongs to the Go configuration format and has no implementation here, so the check ignores it"
            ),
            UnsupportedSettingReason::RegistryPluginsNotImplemented => format!(
                "plugin \"{path}\" names a registry release, and only component files declared with name and component load here, so the check ignores it"
            ),
            UnsupportedSettingReason::RuleGroupsNotImplemented => format!(
                "setting \"{path}\" applies to a rule group, and rules here have no groups, so the check ignores it"
            ),
            UnsupportedSettingReason::RuleOptionsNotImplemented => format!(
                "setting \"{path}\" passes options to a rule that takes none here, so the check ignores it"
            ),
        },
        ConfigurationProblemKind::UnexpectedValueType {
            path,
            expected,
            found,
        } => format!(
            "setting \"{path}\" is {found}, and it must be {}",
            expected_description(*expected)
        ),
        ConfigurationProblemKind::UnknownChoice {
            path,
            value,
            choices,
        } => format!(
            "setting \"{path}\" is \"{value}\", and it must be one of {}",
            quoted_choices(choices)
        ),
        ConfigurationProblemKind::MissingRequiredKey { path, key } => {
            format!("setting \"{path}\" needs the key \"{key}\"")
        }
        ConfigurationProblemKind::EmptyText { path } => {
            format!("setting \"{path}\" is an empty string")
        }
        ConfigurationProblemKind::EmptyList { path } => {
            format!("setting \"{path}\" is an empty list")
        }
        ConfigurationProblemKind::InvalidFilePattern {
            path,
            pattern,
            problems,
        } => format!(
            "setting \"{path}\" holds the invalid file pattern \"{pattern}\": {}",
            filter_pattern_problem_message(problems.first().kind)
        ),
        ConfigurationProblemKind::IgnoreWithoutLocationSelector { path } => format!(
            "ignore \"{path}\" names no file, job, step or uses, so it would ignore the rule everywhere"
        ),
        ConfigurationProblemKind::InvalidDuration { path, text } => format!(
            "setting \"{path}\" is \"{text}\", and it must be a duration such as \"1d\", \"12h\" or \"1h30m\""
        ),
        ConfigurationProblemKind::UnknownRule { path, name, .. } => {
            format!("setting \"{path}\" names the unknown rule \"{name}\"")
        }
        ConfigurationProblemKind::InvalidRunnerLabelPattern {
            path,
            pattern,
            problem,
        } => format!(
            "setting \"{path}\" holds the invalid runner label pattern \"{pattern}\": {}",
            runner_label_pattern_problem(*problem)
        ),
        ConfigurationProblemKind::InvalidLocalActionDirectory {
            path,
            directory,
            defect,
        } => format!(
            "setting \"{path}\" names the action directory \"{directory}\", and {}",
            local_action_directory_defect(*defect)
        ),
        ConfigurationProblemKind::DuplicateLocalActionDirectory { path, directory } => {
            format!("setting \"{path}\" maps the action directory \"./{directory}\" a second time")
        }
        ConfigurationProblemKind::InvalidPositiveWholeNumber { path, text } => {
            format!("setting \"{path}\" is \"{text}\", and it must be a whole number of at least 1")
        }
        ConfigurationProblemKind::InvalidServerVersion { path, text } => format!(
            "setting \"{path}\" is \"{text}\", and it must be a GitHub Enterprise Server version such as \"3.14\""
        ),
        ConfigurationProblemKind::InvalidDayCount { path, text } => format!(
            "setting \"{path}\" is \"{text}\", and it must be a number of days such as \"90d\""
        ),
        ConfigurationProblemKind::DuplicateLifecyclePolicy { path, id } => {
            format!("setting \"{path}\" declares lifecycle policy \"{id}\" a second time")
        }
        ConfigurationProblemKind::NotExactlyOneKey { path, keys } => format!(
            "setting \"{path}\" must hold exactly one of {}",
            keys.iter()
                .map(|key| format!("\"{key}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ConfigurationProblemKind::InvalidTimeoutMinutes { path, text } => format!(
            "setting \"{path}\" is \"{text}\", and it must be a finite number of minutes above zero"
        ),
        ConfigurationProblemKind::TimeoutMinimumAboveMaximum {
            path,
            minimum,
            maximum,
        } => format!(
            "setting \"{path}\" is {}, above max-minutes {}, so no timeout can satisfy both",
            minimum.minutes(),
            maximum.minutes()
        ),
        ConfigurationProblemKind::UnknownRuleCode { path, rule, code } => {
            format!(
                "setting \"{path}\" names code \"{code}\", which rule \"{rule}\" does not declare"
            )
        }
        ConfigurationProblemKind::CodeSettingOfADisabledRule { path, rule, code } => {
            format!("setting \"{path}\" turns on code \"{code}\" of the disabled rule \"{rule}\"")
        }
        ConfigurationProblemKind::InvalidScriptLanguage {
            path,
            problem: InvalidScriptLanguage::Empty,
            ..
        } => format!("setting \"{path}\" names an empty script language"),
        ConfigurationProblemKind::InvalidScriptLanguage {
            path,
            language,
            problem: InvalidScriptLanguage::UnexpectedCharacter(character),
        } => format!(
            "setting \"{path}\" names the script language \"{language}\", which holds {}",
            character_name(*character)
        ),
        ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions { path, language } => {
            format!(
                "setting \"{path}\" lists shell command options for language \"{language}\", and only bash and sh have them"
            )
        }
        ConfigurationProblemKind::UnknownShellOption {
            path,
            language,
            option,
            ..
        } => match unusual_characters(option).as_slice() {
            [] => format!("setting \"{path}\" names \"{option}\", which is no {language} option"),
            named => format!(
                "setting \"{path}\" names \"{option}\", which holds {} and is no {language} option",
                named.join(" and ")
            ),
        },
        ConfigurationProblemKind::DuplicateShellCommand { path, command } => {
            match unusual_characters(command).as_slice() {
                [] => format!(
                    "setting \"{path}\" declares the shell command \"{command}\" a second time"
                ),
                named => format!(
                    "setting \"{path}\" declares the shell command \"{command}\", which holds {}, a second time",
                    named.join(" and ")
                ),
            }
        }
    }
}

fn runner_support_policy_defect(defect: RunnerSupportPolicyDefect) -> &'static str {
    match defect {
        RunnerSupportPolicyDefect::InvalidIdentifierOrDescription => {
            "its id, capability or description is empty, too long, repeated or not lowercase words"
        }
        RunnerSupportPolicyDefect::InvalidUrl => "its url is not an https URL with a host",
        RunnerSupportPolicyDefect::InvalidServiceKind => {
            "its service kind is not github.com, github-data-residency or ghes"
        }
        RunnerSupportPolicyDefect::VersionBoundsWithoutEnterpriseServer => {
            "it bounds the service version of a service other than ghes"
        }
        RunnerSupportPolicyDefect::InvalidServiceVersion => {
            "a service version is not two or three numbers joined by dots"
        }
        RunnerSupportPolicyDefect::EmptyVersionRange => {
            "its min_version is not below its before_version"
        }
        RunnerSupportPolicyDefect::TooManyEntries => {
            "it lists more hosting kinds, systems, architectures or changes than allowed"
        }
        RunnerSupportPolicyDefect::InvalidHosting => "a hosting kind is not hosted or self-hosted",
        RunnerSupportPolicyDefect::InvalidOperatingSystem => {
            "an operating system is not linux, macos or windows"
        }
        RunnerSupportPolicyDefect::InvalidArchitecture => "an architecture is not a lowercase name",
        RunnerSupportPolicyDefect::InvalidInitialState => {
            "its initial state is not supported, deprecated, unsupported or empty"
        }
        RunnerSupportPolicyDefect::InvalidChange => {
            "a change has no valid date or state, or does not come after the change before it"
        }
    }
}

fn json_kind_description(kind: JsonKind) -> &'static str {
    match kind {
        JsonKind::Null => "null",
        JsonKind::Boolean => "a boolean",
        JsonKind::Number => "a number",
        JsonKind::Text => "a string",
        JsonKind::List => "a list",
        JsonKind::Object => "an object",
    }
}

pub(crate) fn runner_snapshot_problem_statement(problem: &RunnerSnapshotProblem) -> String {
    match problem {
        RunnerSnapshotProblem::Undecodable { part, problem } => {
            let document = match part {
                RunnerSnapshotPart::Snapshot => "the runner snapshot",
                RunnerSnapshotPart::Inventory => "the runner inventory in the snapshot",
            };
            let place = |path: &str| {
                if path.is_empty() {
                    document.to_owned()
                } else {
                    format!("member \"{path}\" of {document}")
                }
            };
            match problem {
                JsonShapeProblem::Syntax(detail) => {
                    format!("{document} is invalid JSON: {detail}")
                }
                JsonShapeProblem::WrongType {
                    path,
                    found,
                    expected,
                } => format!(
                    "{} is {}, and it must be {}",
                    place(path),
                    json_kind_description(*found),
                    json_kind_description(*expected)
                ),
                JsonShapeProblem::UnknownMember { path } => {
                    format!("{} is not a member Go reads", place(path))
                }
                JsonShapeProblem::RepeatedMember { path } => {
                    format!("{} appears twice", place(path))
                }
            }
        }
        RunnerSnapshotProblem::InvalidFreshness { freshness } => {
            format!("the runner snapshot has the unknown freshness \"{freshness}\"")
        }
        RunnerSnapshotProblem::ScopeMismatch {
            snapshot_scope,
            requested_scope,
        } => format!(
            "the runner snapshot describes the scope \"{snapshot_scope}\" and the check requests \"{requested_scope}\""
        ),
        RunnerSnapshotProblem::MissingRunners => {
            "the runner inventory in the snapshot has no runners list".to_owned()
        }
        RunnerSnapshotProblem::EmptyOrDuplicateRunnerName { name } => {
            format!("the runner inventory holds the empty or repeated runner name \"{name}\"")
        }
        RunnerSnapshotProblem::InvalidRunnerHosting { runner, hosting } => {
            format!("runner \"{runner}\" has the unknown hosting \"{hosting}\"")
        }
        RunnerSnapshotProblem::InvalidRunnerOperatingSystem {
            runner,
            operating_system,
        } => format!("runner \"{runner}\" has the unknown operating system \"{operating_system}\""),
        RunnerSnapshotProblem::InvalidRunnerCaseSensitivity {
            runner,
            case_sensitivity,
        } => format!("runner \"{runner}\" has the unknown case sensitivity \"{case_sensitivity}\""),
        RunnerSnapshotProblem::EmptyRunnerLabel { runner } => {
            format!("runner \"{runner}\" has an empty label")
        }
        RunnerSnapshotProblem::InvalidSupportCatalogIdentity => {
            "the runner support catalog has no dataset_id or describes another scope".to_owned()
        }
        RunnerSnapshotProblem::InvalidSupportCatalogFreshness { freshness } => {
            format!("the runner support catalog has the unknown freshness \"{freshness}\"")
        }
        RunnerSnapshotProblem::InvalidSupportPolicy { policy, defect } => format!(
            "runner support policy \"{policy}\" is invalid: {}",
            runner_support_policy_defect(*defect)
        ),
    }
}

pub(crate) fn runner_snapshot_problem_help(problem: &RunnerSnapshotProblem) -> &'static str {
    match problem {
        RunnerSnapshotProblem::ScopeMismatch { .. } => {
            "pass the scope of the snapshot with --runner-scope, or record the snapshot for this scope"
        }
        RunnerSnapshotProblem::InvalidFreshness { .. }
        | RunnerSnapshotProblem::InvalidSupportCatalogFreshness { .. } => {
            "use fresh, stale or missing"
        }
        RunnerSnapshotProblem::Undecodable { .. }
        | RunnerSnapshotProblem::MissingRunners
        | RunnerSnapshotProblem::EmptyOrDuplicateRunnerName { .. }
        | RunnerSnapshotProblem::InvalidRunnerHosting { .. }
        | RunnerSnapshotProblem::InvalidRunnerOperatingSystem { .. }
        | RunnerSnapshotProblem::InvalidRunnerCaseSensitivity { .. }
        | RunnerSnapshotProblem::EmptyRunnerLabel { .. }
        | RunnerSnapshotProblem::InvalidSupportCatalogIdentity
        | RunnerSnapshotProblem::InvalidSupportPolicy { .. } => {
            "fix the file passed with --runner-snapshot"
        }
    }
}
