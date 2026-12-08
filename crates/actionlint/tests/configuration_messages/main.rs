use actionlint::configuration::{
    ConfigurationFormat, ConfigurationProblemKind, ExpectedValue, LocalActionDirectoryDefect,
    SettingPath, UnsupportedSettingReason, parse_configuration_file,
};
use actionlint::configuration_problem_message;
use actionlint::source_text::{SourceId, SourceText};
use actionlint_builtin_rules::RunnerLabelPatternProblem;

fn path(text: &str) -> SettingPath {
    text.split('.')
        .fold(SettingPath::root(), |path, key| path.key(key))
}

fn problem_kind(text: &str, format: ConfigurationFormat) -> ConfigurationProblemKind {
    let source = SourceText::new(SourceId::new(0), "configuration", text).unwrap();
    parse_configuration_file(&source, format).problems[0]
        .kind
        .clone()
}

#[test]
fn every_configuration_problem_has_a_message() {
    let cases = [
        (
            problem_kind("a: [\n", ConfigurationFormat::Yaml),
            "the configuration is invalid YAML: flow collection is never closed",
        ),
        (
            ConfigurationProblemKind::InvalidJsonSyntax {
                detail: "Unexpected token".to_owned(),
            },
            "the configuration is invalid JSON: Unexpected token",
        ),
        (
            ConfigurationProblemKind::InvalidTomlSyntax {
                detail: "invalid array".to_owned(),
            },
            "the configuration is invalid TOML: invalid array",
        ),
        (
            ConfigurationProblemKind::MoreThanOneYamlDocument,
            "the configuration holds a second YAML document; keep the settings in one document",
        ),
        (
            ConfigurationProblemKind::UnresolvableYamlAlias {
                name: "base".to_owned(),
            },
            "alias \"*base\" names no anchor defined before it, so its value is unknown",
        ),
        (
            ConfigurationProblemKind::TruncatedYamlTree,
            "the configuration nests deeper or holds more nodes than the YAML parser reads",
        ),
        (
            ConfigurationProblemKind::KeyIsNotText { found: "a list" },
            "a configuration key must be a string, and this key is a list",
        ),
        (
            ConfigurationProblemKind::DuplicateKey {
                key: "files".to_owned(),
            },
            "key \"files\" appears twice in this mapping; keep one",
        ),
        (
            ConfigurationProblemKind::UnknownKey {
                path: path("lint.mystery"),
            },
            "setting \"lint.mystery\" is not a configuration setting",
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: path("tools"),
                reason: UnsupportedSettingReason::NotImplemented,
            },
            "setting \"tools\" belongs to the Go configuration format and has no implementation here, so the check ignores it",
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: SettingPath::root().key("plugins").index(0),
                reason: UnsupportedSettingReason::RegistryPluginsNotImplemented,
            },
            "plugin \"plugins[0]\" names a registry release, and only component files declared with name and component load here, so the check ignores it",
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: path("lint.rules.security"),
                reason: UnsupportedSettingReason::RuleGroupsNotImplemented,
            },
            "setting \"lint.rules.security\" applies to a rule group, and rules here have no groups, so the check ignores it; set the level of each rule",
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: path("lint.rules.security.unpinned-reference.options"),
                reason: UnsupportedSettingReason::RuleOptionsNotImplemented,
            },
            "setting \"lint.rules.security.unpinned-reference.options\" passes options to a rule that takes none here, so the check ignores it",
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("files"),
                expected: ExpectedValue::Mapping,
                found: "a list",
            },
            "setting \"files\" is a list, and it must be a mapping",
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("files.excludes"),
                expected: ExpectedValue::List,
                found: "a string",
            },
            "setting \"files.excludes\" is a string, and it must be a list",
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("ignores"),
                expected: ExpectedValue::Text,
                found: "a number",
            },
            "setting \"ignores\" is a number, and it must be a string",
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("network.offline"),
                expected: ExpectedValue::Boolean,
                found: "a string",
            },
            "setting \"network.offline\" is a string, and it must be a boolean",
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("plugins"),
                expected: ExpectedValue::TextOrMapping,
                found: "a number",
            },
            "setting \"plugins\" is a number, and it must be a string or a mapping",
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("lint.rules.correctness.job-id"),
                expected: ExpectedValue::RuleLevel,
                found: "a number",
            },
            "setting \"lint.rules.correctness.job-id\" is a number, and it must be a rule level: default, off, on, info, warn, error, true, false or null",
        ),
        (
            ConfigurationProblemKind::UnknownChoice {
                path: path("lint.rules.preset"),
                value: "most".to_owned(),
                choices: &["recommended", "all", "none"],
            },
            "setting \"lint.rules.preset\" is \"most\", and it must be one of \"recommended\", \"all\", \"none\"",
        ),
        (
            ConfigurationProblemKind::MissingRequiredKey {
                path: path("ignores"),
                key: "rule",
            },
            "setting \"ignores\" needs the key \"rule\"",
        ),
        (
            ConfigurationProblemKind::EmptyText {
                path: path("network.cache-directory"),
            },
            "setting \"network.cache-directory\" is an empty string",
        ),
        (
            problem_kind("files: { excludes: [\"[\"] }\n", ConfigurationFormat::Yaml),
            "setting \"files.excludes[0]\" holds the invalid file pattern \"[\": has a character class without \"]\"",
        ),
        (
            ConfigurationProblemKind::IgnoreWithoutLocationSelector {
                path: path("ignores"),
            },
            "ignore \"ignores\" names no file, job, step or uses, so it would ignore the rule everywhere; name at least one, or disable the rule",
        ),
        (
            ConfigurationProblemKind::InvalidDuration {
                path: path("network.refetch-named-references-after"),
                text: "soon".to_owned(),
            },
            "setting \"network.refetch-named-references-after\" is \"soon\", and it must be a duration such as \"1d\", \"12h\" or \"1h30m\"",
        ),
        (
            ConfigurationProblemKind::UnknownRule {
                path: path("lint.rules.disable"),
                name: "globb".to_owned(),
                closest: Some("glob".to_owned()),
            },
            "setting \"lint.rules.disable\" names the unknown rule \"globb\"; did you mean \"glob\"?",
        ),
        (
            ConfigurationProblemKind::UnknownRule {
                path: path("lint.rules.disable"),
                name: "missing-file".to_owned(),
                closest: None,
            },
            "setting \"lint.rules.disable\" names the unknown rule \"missing-file\"",
        ),
        (
            ConfigurationProblemKind::UnknownRuleCode {
                path: path("ignores"),
                rule: "job-id".to_owned(),
                code: "nope".to_owned(),
            },
            "setting \"ignores\" names code \"nope\", which rule \"job-id\" does not declare",
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "a\\".to_owned(),
                problem: RunnerLabelPatternProblem::TrailingBackslash,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"a\\\": it ends in a backslash that escapes nothing",
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "[a".to_owned(),
                problem: RunnerLabelPatternProblem::UnterminatedCharacterClass,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"[a\": a character class opened with [ has no closing ]",
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "[]".to_owned(),
                problem: RunnerLabelPatternProblem::EmptyCharacterClass,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"[]\": a character class lists no character",
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "[a-]".to_owned(),
                problem: RunnerLabelPatternProblem::MalformedCharacterRange,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"[a-]\": a character class holds an unescaped - or ] outside a range of two characters",
        ),
        (
            ConfigurationProblemKind::InvalidLocalActionDirectory {
                path: path("local-actions"),
                directory: "a".to_owned(),
                defect: LocalActionDirectoryDefect::MissingPrefix,
            },
            "setting \"local-actions\" names the action directory \"a\", and it must start with ./ or $/",
        ),
        (
            ConfigurationProblemKind::InvalidLocalActionDirectory {
                path: path("local-actions"),
                directory: "./a:b".to_owned(),
                defect: LocalActionDirectoryDefect::NotLiteral,
            },
            "setting \"local-actions\" names the action directory \"./a:b\", and it must be a literal repository path without a backslash, a colon, a control character or ${{",
        ),
        (
            ConfigurationProblemKind::InvalidLocalActionDirectory {
                path: path("local-actions"),
                directory: "./..".to_owned(),
                defect: LocalActionDirectoryDefect::EscapesRepository,
            },
            "setting \"local-actions\" names the action directory \"./..\", and it leads outside the repository",
        ),
        (
            ConfigurationProblemKind::DuplicateLocalActionDirectory {
                path: path("local-actions"),
                directory: "a".to_owned(),
            },
            "setting \"local-actions\" maps the action directory \"./a\" a second time; keep one mapping",
        ),
    ];
    for (kind, message) in cases {
        assert_eq!(configuration_problem_message(&kind), message, "{kind:?}");
    }
}
