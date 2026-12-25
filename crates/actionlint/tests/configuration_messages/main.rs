use actionlint::configuration::{
    ConfigurationFormat, ConfigurationProblemKind, ExpectedValue, JsonKind, JsonShapeProblem,
    LocalActionDirectoryDefect, RunnerSnapshotPart, RunnerSnapshotProblem,
    RunnerSupportPolicyDefect, SettingPath, UnsupportedSettingReason, parse_configuration_file,
};
use actionlint::source_text::{SourceId, SourceText};
use actionlint::{CheckError, configuration_problem_wording};
use actionlint_builtin_rules::TimeoutMinutes;
use actionlint_glob_matching::RunnerLabelPatternProblem;
use actionlint_project_model::step_shells::InvalidScriptLanguage;
use indoc::indoc;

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
            None,
        ),
        (
            problem_kind(
                indoc! {"
                    %FOO bar
                    ---
                    a: 1
                "},
                ConfigurationFormat::Yaml,
            ),
            "the configuration is invalid YAML: GitHub rejects the directive %FOO",
            Some("it reads only %YAML and %TAG"),
        ),
        (
            ConfigurationProblemKind::InvalidJsonSyntax {
                detail: "Unexpected token".to_owned(),
            },
            "the configuration is invalid JSON: Unexpected token",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidTomlSyntax {
                detail: "invalid array".to_owned(),
            },
            "the configuration is invalid TOML: invalid array",
            None,
        ),
        (
            ConfigurationProblemKind::MoreThanOneYamlDocument,
            "the configuration holds a second YAML document",
            Some("keep the settings in one document"),
        ),
        (
            ConfigurationProblemKind::UnresolvableYamlAlias {
                name: "base".to_owned(),
            },
            "alias \"*base\" names no anchor defined before it, so its value is unknown",
            None,
        ),
        (
            ConfigurationProblemKind::TruncatedYamlTree,
            "the configuration nests deeper or holds more nodes than the YAML parser reads",
            None,
        ),
        (
            ConfigurationProblemKind::KeyIsNotText { found: "a list" },
            "a configuration key must be a string, and this key is a list",
            None,
        ),
        (
            ConfigurationProblemKind::DuplicateKey {
                key: "files".to_owned(),
            },
            "key \"files\" appears twice in this mapping",
            Some("keep one"),
        ),
        (
            ConfigurationProblemKind::UnknownKey {
                path: path("lint.mystery"),
            },
            "setting \"lint.mystery\" is not a configuration setting",
            None,
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: path("tools"),
                reason: UnsupportedSettingReason::NotImplemented,
            },
            "setting \"tools\" belongs to the Go configuration format and has no implementation here, so the check ignores it",
            None,
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: SettingPath::root().key("plugins").index(0),
                reason: UnsupportedSettingReason::RegistryPluginsNotImplemented,
            },
            "plugin \"plugins[0]\" names a registry release, and only component files declared with name and component load here, so the check ignores it",
            None,
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: path("lint.rules.security"),
                reason: UnsupportedSettingReason::RuleGroupsNotImplemented,
            },
            "setting \"lint.rules.security\" applies to a rule group, and rules here have no groups, so the check ignores it",
            Some("set the level of each rule"),
        ),
        (
            ConfigurationProblemKind::UnsupportedSetting {
                path: path("lint.rules.security.unpinned-reference.options"),
                reason: UnsupportedSettingReason::RuleOptionsNotImplemented,
            },
            "setting \"lint.rules.security.unpinned-reference.options\" passes options to a rule that takes none here, so the check ignores it",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("files"),
                expected: ExpectedValue::Mapping,
                found: "a list",
            },
            "setting \"files\" is a list, and it must be a mapping",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("files.excludes"),
                expected: ExpectedValue::List,
                found: "a string",
            },
            "setting \"files.excludes\" is a string, and it must be a list",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("ignores"),
                expected: ExpectedValue::Text,
                found: "a number",
            },
            "setting \"ignores\" is a number, and it must be a string",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("network.offline"),
                expected: ExpectedValue::Boolean,
                found: "a string",
            },
            "setting \"network.offline\" is a string, and it must be a boolean",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("plugins"),
                expected: ExpectedValue::TextOrMapping,
                found: "a number",
            },
            "setting \"plugins\" is a number, and it must be a string or a mapping",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("lint.rules.correctness.job-id"),
                expected: ExpectedValue::RuleLevel,
                found: "a number",
            },
            "setting \"lint.rules.correctness.job-id\" is a number, and it must be a rule level: default, off, on, info, warn, error, true, false or null",
            None,
        ),
        (
            ConfigurationProblemKind::UnknownChoice {
                path: path("lint.rules.preset"),
                value: "most".to_owned(),
                choices: &["recommended", "all", "none"],
            },
            "setting \"lint.rules.preset\" is \"most\", and it must be one of \"recommended\", \"all\", \"none\"",
            None,
        ),
        (
            ConfigurationProblemKind::MissingRequiredKey {
                path: path("ignores"),
                key: "rule",
            },
            "setting \"ignores\" needs the key \"rule\"",
            None,
        ),
        (
            ConfigurationProblemKind::EmptyText {
                path: path("network.cache-directory"),
            },
            "setting \"network.cache-directory\" is an empty string",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidPositiveWholeNumber {
                path: path(
                    "lint.rules.conventions.excessive-macos-runner-usage.options.max-macos-jobs-per-matrix",
                ),
                text: "0".to_owned(),
            },
            "setting \"lint.rules.conventions.excessive-macos-runner-usage.options.max-macos-jobs-per-matrix\" is \"0\", and it must be a whole number of at least 1",
            None,
        ),
        (
            ConfigurationProblemKind::EmptyList {
                path: path("lint.rules.security.missing-permissions.options.require-at"),
            },
            "setting \"lint.rules.security.missing-permissions.options.require-at\" is an empty list",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidServerVersion {
                path: path("repository.service.version"),
                text: "3".to_owned(),
            },
            "setting \"repository.service.version\" is \"3\", and it must be a GitHub Enterprise Server version such as \"3.14\"",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidDayCount {
                path: SettingPath::root()
                    .key("lint")
                    .key("lifecycle")
                    .key("policies")
                    .index(0)
                    .key("notifications")
                    .index(0)
                    .key("starts")
                    .key("before"),
                text: "90".to_owned(),
            },
            "setting \"lint.lifecycle.policies[0].notifications[0].starts.before\" is \"90\", and it must be a number of days such as \"90d\"",
            None,
        ),
        (
            ConfigurationProblemKind::DuplicateLifecyclePolicy {
                path: SettingPath::root()
                    .key("lint")
                    .key("lifecycle")
                    .key("policies")
                    .index(1),
                id: "early".to_owned(),
            },
            "setting \"lint.lifecycle.policies[1]\" declares lifecycle policy \"early\" a second time",
            Some("give each policy its own id"),
        ),
        (
            ConfigurationProblemKind::NotExactlyOneKey {
                path: SettingPath::root()
                    .key("lint")
                    .key("lifecycle")
                    .key("policies")
                    .index(0)
                    .key("notifications")
                    .index(0)
                    .key("starts"),
                keys: &["before", "on"],
            },
            "setting \"lint.lifecycle.policies[0].notifications[0].starts\" must hold exactly one of \"before\", \"on\"",
            Some("keep one of \"before\", \"on\""),
        ),
        (
            problem_kind("files: { excludes: [\"[\"] }\n", ConfigurationFormat::Yaml),
            "setting \"files.excludes[0]\" holds the invalid file pattern \"[\": has a character class without \"]\"",
            None,
        ),
        (
            ConfigurationProblemKind::IgnoreWithoutLocationSelector {
                path: path("ignores"),
            },
            "ignore \"ignores\" names no file, job, step or uses, so it would ignore the rule everywhere",
            Some("name at least one, or disable the rule"),
        ),
        (
            ConfigurationProblemKind::InvalidDuration {
                path: path("network.refetch-named-references-after"),
                text: "soon".to_owned(),
            },
            "setting \"network.refetch-named-references-after\" is \"soon\", and it must be a duration such as \"1d\", \"12h\" or \"1h30m\"",
            None,
        ),
        (
            ConfigurationProblemKind::UnknownRule {
                path: path("lint.rules.disable"),
                name: "globb".to_owned(),
                closest: Some("glob".to_owned()),
            },
            "setting \"lint.rules.disable\" names the unknown rule \"globb\"",
            Some("write \"glob\" instead"),
        ),
        (
            ConfigurationProblemKind::UnknownRule {
                path: path("lint.rules.disable"),
                name: "missing-file".to_owned(),
                closest: None,
            },
            "setting \"lint.rules.disable\" names the unknown rule \"missing-file\"",
            None,
        ),
        (
            ConfigurationProblemKind::UnknownRuleCode {
                path: path("ignores"),
                rule: "job-id".to_owned(),
                code: "nope".to_owned(),
            },
            "setting \"ignores\" names code \"nope\", which rule \"job-id\" does not declare",
            None,
        ),
        (
            ConfigurationProblemKind::CodeSettingOfADisabledRule {
                path: path("lint.rules.correctness.opt-in/opted-in"),
                rule: "opt-in".to_owned(),
                code: "opted-in".to_owned(),
            },
            "setting \"lint.rules.correctness.opt-in/opted-in\" turns on code \"opted-in\" of the disabled rule \"opt-in\"",
            Some("set \"opt-in\" to \"on\" as well"),
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "a\\".to_owned(),
                problem: RunnerLabelPatternProblem::TrailingBackslash,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"a\\\": it ends in a backslash that escapes nothing",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "[a".to_owned(),
                problem: RunnerLabelPatternProblem::UnterminatedCharacterClass,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"[a\": a character class opened with [ has no closing ]",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "[]".to_owned(),
                problem: RunnerLabelPatternProblem::EmptyCharacterClass,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"[]\": a character class lists no character",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidRunnerLabelPattern {
                path: path("repository.runners"),
                pattern: "[a-]".to_owned(),
                problem: RunnerLabelPatternProblem::MalformedCharacterRange,
            },
            "setting \"repository.runners\" holds the invalid runner label pattern \"[a-]\": a character class holds an unescaped - or ] outside a range of two characters",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidLocalActionDirectory {
                path: path("local-actions"),
                directory: "a".to_owned(),
                defect: LocalActionDirectoryDefect::MissingPrefix,
            },
            "setting \"local-actions\" names the action directory \"a\", and it must start with ./ or $/",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidLocalActionDirectory {
                path: path("local-actions"),
                directory: "./a:b".to_owned(),
                defect: LocalActionDirectoryDefect::NotLiteral,
            },
            "setting \"local-actions\" names the action directory \"./a:b\", and it must be a literal repository path without a backslash, a colon, a control character or ${{",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidLocalActionDirectory {
                path: path("local-actions"),
                directory: "./..".to_owned(),
                defect: LocalActionDirectoryDefect::EscapesRepository,
            },
            "setting \"local-actions\" names the action directory \"./..\", and it leads outside the repository",
            None,
        ),
        (
            ConfigurationProblemKind::DuplicateLocalActionDirectory {
                path: path("local-actions"),
                directory: "a".to_owned(),
            },
            "setting \"local-actions\" maps the action directory \"./a\" a second time",
            Some("keep one mapping"),
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: SettingPath::root().key("local-actions").key("./number"),
                expected: ExpectedValue::Text,
                found: "a number",
            },
            "setting \"local-actions../number\" is a number, and it must be a string",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("repository.variables.BAR"),
                expected: ExpectedValue::TextOrNull,
                found: "a number",
            },
            "setting \"repository.variables.BAR\" is a number, and it must be a string or null",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("repository.secrets"),
                expected: ExpectedValue::List,
                found: "a mapping",
            },
            "setting \"repository.secrets\" is a mapping, and it must be a list",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidTimeoutMinutes {
                path: path("lint.rules.conventions.job-timeout.options.min-minutes"),
                text: "0".to_owned(),
            },
            "setting \"lint.rules.conventions.job-timeout.options.min-minutes\" is \"0\", and it must be a finite number of minutes above zero",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidTimeoutMinutes {
                path: path("lint.rules.conventions.job-timeout.options.max-minutes"),
                text: ".inf".to_owned(),
            },
            "setting \"lint.rules.conventions.job-timeout.options.max-minutes\" is \".inf\", and it must be a finite number of minutes above zero",
            None,
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("lint.rules.conventions.job-timeout.options.max-minutes"),
                expected: ExpectedValue::Number,
                found: "a string",
            },
            "setting \"lint.rules.conventions.job-timeout.options.max-minutes\" is a string, and it must be a number",
            None,
        ),
        (
            ConfigurationProblemKind::TimeoutMinimumAboveMaximum {
                path: path("lint.rules.conventions.job-timeout.options.min-minutes"),
                minimum: TimeoutMinutes::new(90.0).unwrap(),
                maximum: TimeoutMinutes::new(60.0).unwrap(),
            },
            "setting \"lint.rules.conventions.job-timeout.options.min-minutes\" is 90, above max-minutes 60, so no timeout can satisfy both",
            Some("lower min-minutes or raise max-minutes"),
        ),
        (
            ConfigurationProblemKind::UnexpectedValueType {
                path: path("lint.rules.conventions.job-timeout.options"),
                expected: ExpectedValue::Mapping,
                found: "a number",
            },
            "setting \"lint.rules.conventions.job-timeout.options\" is a number, and it must be a mapping",
            None,
        ),
        (
            ConfigurationProblemKind::UnknownKey {
                path: path("lint.rules.conventions.job-timeout.options.minutes"),
            },
            "setting \"lint.rules.conventions.job-timeout.options.minutes\" is not a configuration setting",
            None,
        ),
        (
            ConfigurationProblemKind::InvalidScriptLanguage {
                path: SettingPath::root().key("shells").index(0).key("language"),
                language: "TypeScript".to_owned(),
                problem: InvalidScriptLanguage::UnexpectedCharacter('T'),
            },
            "setting \"shells[0].language\" names the script language \"TypeScript\", which holds \"T\"",
            Some(
                "write lower-case letters, digits, \"+\", \"#\", \".\", \"_\" or \"-\", starting with a letter or a digit",
            ),
        ),
        (
            ConfigurationProblemKind::InvalidScriptLanguage {
                path: SettingPath::root().key("shells").index(0).key("language"),
                language: "ba\u{200B}sh".to_owned(),
                problem: InvalidScriptLanguage::UnexpectedCharacter('\u{200B}'),
            },
            "setting \"shells[0].language\" names the script language \"ba\u{200B}sh\", which holds U+200B",
            Some(
                "write lower-case letters, digits, \"+\", \"#\", \".\", \"_\" or \"-\", starting with a letter or a digit",
            ),
        ),
        (
            ConfigurationProblemKind::InvalidScriptLanguage {
                path: SettingPath::root().key("shells").index(0).key("language"),
                language: String::new(),
                problem: InvalidScriptLanguage::Empty,
            },
            "setting \"shells[0].language\" names an empty script language",
            Some(
                "write lower-case letters, digits, \"+\", \"#\", \".\", \"_\" or \"-\", starting with a letter or a digit",
            ),
        ),
        (
            ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions {
                path: SettingPath::root().key("shells").index(0).key("options"),
                language: "rust".to_owned(),
            },
            "setting \"shells[0].options\" lists shell command options for language \"rust\", and only bash and sh have them",
            Some("remove the options"),
        ),
        (
            ConfigurationProblemKind::UnknownShellOption {
                path: SettingPath::root()
                    .key("shells")
                    .index(0)
                    .key("options")
                    .index(1),
                language: "bash".to_owned(),
                option: "errexti".to_owned(),
                closest: Some("errexit".to_owned()),
            },
            "setting \"shells[0].options[1]\" names \"errexti\", which is no bash option",
            Some("write \"errexit\" instead"),
        ),
        (
            ConfigurationProblemKind::UnknownShellOption {
                path: SettingPath::root()
                    .key("shells")
                    .index(0)
                    .key("options")
                    .index(0),
                language: "sh".to_owned(),
                option: "pipefail".to_owned(),
                closest: None,
            },
            "setting \"shells[0].options[0]\" names \"pipefail\", which is no sh option",
            None,
        ),
        (
            ConfigurationProblemKind::UnknownShellOption {
                path: SettingPath::root()
                    .key("shells")
                    .index(0)
                    .key("options")
                    .index(0),
                language: "bash".to_owned(),
                option: "erre\u{200B}xit".to_owned(),
                closest: None,
            },
            "setting \"shells[0].options[0]\" names \"erre\u{200B}xit\", which holds U+200B and is no bash option",
            None,
        ),
        (
            ConfigurationProblemKind::DuplicateShellCommand {
                path: SettingPath::root().key("shells").index(3).key("command"),
                command: "bash\u{00A0}{0}".to_owned(),
            },
            "setting \"shells[3].command\" declares the shell command \"bash\u{00A0}{0}\", which holds U+00A0, a second time",
            Some("keep one entry"),
        ),
        (
            ConfigurationProblemKind::DuplicateShellCommand {
                path: SettingPath::root().key("shells").index(2).key("command"),
                command: "nix develop -c bash {0}".to_owned(),
            },
            "setting \"shells[2].command\" declares the shell command \"nix develop -c bash {0}\" a second time",
            Some("keep one entry"),
        ),
    ];
    for (kind, statement, help) in cases {
        let wording = configuration_problem_wording(&kind);
        similar_asserts::assert_eq!(
            actual: (wording.statement(), wording.help()),
            expected: (statement, help),
            "{kind:?}"
        );
    }
}

#[test]
fn every_runner_snapshot_problem_has_a_message() {
    let policy = |defect: RunnerSupportPolicyDefect| RunnerSnapshotProblem::InvalidSupportPolicy {
        policy: "gpu-support".to_owned(),
        defect,
    };
    let fix_the_file = Some("fix the file passed with --runner-snapshot");
    let cases = [
        (
            RunnerSnapshotProblem::Undecodable {
                part: RunnerSnapshotPart::Snapshot,
                problem: JsonShapeProblem::Syntax("EOF while parsing an object".to_owned()),
            },
            "the runner snapshot is invalid JSON: EOF while parsing an object",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::Undecodable {
                part: RunnerSnapshotPart::Inventory,
                problem: JsonShapeProblem::WrongType {
                    path: String::new(),
                    found: JsonKind::Number,
                    expected: JsonKind::Object,
                },
            },
            "the runner inventory in the snapshot is a number, and it must be an object",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::Undecodable {
                part: RunnerSnapshotPart::Inventory,
                problem: JsonShapeProblem::WrongType {
                    path: "runners[0].labels[1]".to_owned(),
                    found: JsonKind::Null,
                    expected: JsonKind::Text,
                },
            },
            "member \"runners[0].labels[1]\" of the runner inventory in the snapshot is null, and it must be a string",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::Undecodable {
                part: RunnerSnapshotPart::Snapshot,
                problem: JsonShapeProblem::WrongType {
                    path: "complete".to_owned(),
                    found: JsonKind::List,
                    expected: JsonKind::Boolean,
                },
            },
            "member \"complete\" of the runner snapshot is a list, and it must be a boolean",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::Undecodable {
                part: RunnerSnapshotPart::Snapshot,
                problem: JsonShapeProblem::UnknownMember {
                    path: "extra".to_owned(),
                },
            },
            "member \"extra\" of the runner snapshot is not a member Go reads",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::Undecodable {
                part: RunnerSnapshotPart::Inventory,
                problem: JsonShapeProblem::RepeatedMember {
                    path: "support.policies[0].id".to_owned(),
                },
            },
            "member \"support.policies[0].id\" of the runner inventory in the snapshot appears twice",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::InvalidFreshness {
                freshness: "old".to_owned(),
            },
            "the runner snapshot has the unknown freshness \"old\"",
            Some("use fresh, stale or missing"),
        ),
        (
            RunnerSnapshotProblem::ScopeMismatch {
                snapshot_scope: "octo-org/example".to_owned(),
                requested_scope: "repo".to_owned(),
            },
            "the runner snapshot describes the scope \"octo-org/example\" and the check requests \"repo\"",
            Some(
                "pass the scope of the snapshot with --runner-scope, or record the snapshot for this scope",
            ),
        ),
        (
            RunnerSnapshotProblem::MissingRunners,
            "the runner inventory in the snapshot has no runners list",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::EmptyOrDuplicateRunnerName {
                name: "builder".to_owned(),
            },
            "the runner inventory holds the empty or repeated runner name \"builder\"",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::InvalidRunnerHosting {
                runner: "builder".to_owned(),
                hosting: "cloud".to_owned(),
            },
            "runner \"builder\" has the unknown hosting \"cloud\"",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::InvalidRunnerOperatingSystem {
                runner: "builder".to_owned(),
                operating_system: "freebsd".to_owned(),
            },
            "runner \"builder\" has the unknown operating system \"freebsd\"",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::InvalidRunnerCaseSensitivity {
                runner: "builder".to_owned(),
                case_sensitivity: "mixed".to_owned(),
            },
            "runner \"builder\" has the unknown case sensitivity \"mixed\"",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::EmptyRunnerLabel {
                runner: "builder".to_owned(),
            },
            "runner \"builder\" has an empty label",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::InvalidSupportCatalogIdentity,
            "the runner support catalog has no dataset_id or describes another scope",
            fix_the_file,
        ),
        (
            RunnerSnapshotProblem::InvalidSupportCatalogFreshness {
                freshness: "old".to_owned(),
            },
            "the runner support catalog has the unknown freshness \"old\"",
            Some("use fresh, stale or missing"),
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidIdentifierOrDescription),
            "runner support policy \"gpu-support\" is invalid: its id, capability or description is empty, too long, repeated or not lowercase words",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidUrl),
            "runner support policy \"gpu-support\" is invalid: its url is not an https URL with a host",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidServiceKind),
            "runner support policy \"gpu-support\" is invalid: its service kind is not github.com, github-data-residency or ghes",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::VersionBoundsWithoutEnterpriseServer),
            "runner support policy \"gpu-support\" is invalid: it bounds the service version of a service other than ghes",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidServiceVersion),
            "runner support policy \"gpu-support\" is invalid: a service version is not two or three numbers joined by dots",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::EmptyVersionRange),
            "runner support policy \"gpu-support\" is invalid: its min_version is not below its before_version",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::TooManyEntries),
            "runner support policy \"gpu-support\" is invalid: it lists more hosting kinds, systems, architectures or changes than allowed",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidHosting),
            "runner support policy \"gpu-support\" is invalid: a hosting kind is not hosted or self-hosted",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidOperatingSystem),
            "runner support policy \"gpu-support\" is invalid: an operating system is not linux, macos or windows",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidArchitecture),
            "runner support policy \"gpu-support\" is invalid: an architecture is not a lowercase name",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidInitialState),
            "runner support policy \"gpu-support\" is invalid: its initial state is not supported, deprecated, unsupported or empty",
            fix_the_file,
        ),
        (
            policy(RunnerSupportPolicyDefect::InvalidChange),
            "runner support policy \"gpu-support\" is invalid: a change has no valid date or state, or does not come after the change before it",
            fix_the_file,
        ),
    ];
    for (problem, statement, help) in cases {
        let error = CheckError::RunnerSnapshot(problem);
        similar_asserts::assert_eq!(
            actual: (error.to_string(), error.help()),
            expected: (statement.to_owned(), help),
            "{error:?}"
        );
    }
}

#[test]
fn a_runner_target_without_a_provider_has_a_message() {
    let error = CheckError::NoRunnerProviderForTarget {
        target: "custom".to_owned(),
    };
    similar_asserts::assert_eq!(
        actual: (error.to_string(), error.help()),
        expected: (
            "no runner provider serves the runner target \"custom\" of the runs-on in this project"
                .to_owned(),
            Some("pass --runner-target github"),
        ),
    );
}
