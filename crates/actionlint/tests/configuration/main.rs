mod enforced_lifecycle_policies;
mod go_rule_names;
mod lifecycle_and_service;
mod runner_snapshot;

use indoc::indoc;
use std::time::Duration;

use actionlint_yaml_syntax::YamlSyntaxProblemKind;

use actionlint::configuration::CONFIGURATION_FILE_CANDIDATES;
use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::ConfigurationProblemKind;
use actionlint::configuration::ConfigurationProblemSeverity;
use actionlint::configuration::ExpectedValue;
use actionlint::configuration::ForbiddenSuppressionOptions;
use actionlint::configuration::ForbiddenSuppressionReport;
use actionlint::configuration::LocalActionDirectoryDefect;
use actionlint::configuration::ParsedConfigurationFile;
use actionlint::configuration::RuleLevel;
use actionlint::configuration::RuleOptions;
use actionlint::configuration::RulePreset;
use actionlint::configuration::SettingPath;
use actionlint::configuration::UnsupportedSettingReason;
use actionlint::configuration::default_configuration_file_path;
use actionlint::configuration::duration_text;
use actionlint::configuration::parse_configuration_file;
use actionlint::configuration::parse_configuration_tree;
use actionlint::configuration::parse_duration;
use actionlint::configuration::resolve_lint_settings;
use actionlint_builtin_rules::JobTimeoutLimits;
use actionlint_builtin_rules::MacOsJobsPerMatrixLimit;
use actionlint_builtin_rules::PermissionRequirement;
use actionlint_builtin_rules::RepositoryRunnerLabels;
use actionlint_builtin_rules::TimeoutMinutes;
use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_glob_matching::RunnerLabelPatternProblem;
use actionlint_project_model::step_shells::InvalidScriptLanguage;
use actionlint_project_model::step_shells::ShellOptionGroup;
use actionlint_rule_analysis::rule_declarations::DeclaredCode;
use actionlint_rule_analysis::rule_declarations::DeclaredCodeFamily;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_selectors::RuleCheck;
use actionlint_rule_analysis::rule_selectors::SuppressionSelector;
use actionlint_rule_analysis::suppression::ForbiddenRules;
use actionlint_rule_analysis::suppression::ForbiddenSuppressionReporting;
use actionlint_rule_analysis::suppression::SuppressionPermission;
use actionlint_source_text::SourceId;
use actionlint_source_text::SourceText;

fn parse(text: &str, format: ConfigurationFormat) -> ParsedConfigurationFile {
    let source = SourceText::new(SourceId::new(7), "actionlint.config", text).unwrap();
    parse_configuration_file(&source, format)
}

fn problem_kinds(parsed: &ParsedConfigurationFile) -> Vec<ConfigurationProblemKind> {
    parsed
        .problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect()
}

fn problems_under_their_text<'text>(
    parsed: &ParsedConfigurationFile,
    text: &'text str,
) -> Vec<(&'text str, ConfigurationProblemKind)> {
    parsed
        .problems
        .iter()
        .map(|problem| (slice(text, problem.span), problem.kind.clone()))
        .collect()
}

fn path(segments: &[&str]) -> SettingPath {
    segments
        .iter()
        .fold(SettingPath::root(), |path, segment| path.key(segment))
}

fn slice(text: &str, span: actionlint_source_text::Span) -> &str {
    text.get(span.start().to_usize()..span.end().to_usize())
        .unwrap_or_default()
}

const YAML: &str = indoc! {r#"
    # yaml-language-server: $schema=x
    lint:
      rules:
        preset: all
        correctness:
          deprecated-commands: warn
          job-id: false
        conventions:
          job-timeout:
            level: error
          forbidden-suppression:
            level: on
            options: { rules: [job-id], report: suppression }
        disable: [glob]
    ignores:
      - rule: job-id
        file: .github/workflows/*.yml
        reason: generated
    plugins:
      - name: example
        component: plugins/example.wasm
        options: { exclude: [SC2086], severity: warning, depth: 2, strict: true }
    files:
      includes: ["**/*.yml", "!skip/**"]
      excludes: ["**/testdata/**"]
    network:
      offline: true
      cache-directory: .cache/actionlint
      refetch-named-references-after: 1h30m
"#};

const TOML: &str = indoc! {r#"
    #:schema x
    [lint.rules]
    preset = "all"
    disable = ["glob"]

    [lint.rules.correctness]
    deprecated-commands = "warn"
    job-id = false

    [lint.rules.conventions]
    job-timeout = { level = "error" }
    forbidden-suppression = { level = "on", options = { rules = ["job-id"], report = "suppression" } }

    [[ignores]]
    rule = "job-id"
    file = ".github/workflows/*.yml"
    reason = "generated"

    [[plugins]]
    name = "example"
    component = "plugins/example.wasm"
    options = { exclude = ["SC2086"], severity = "warning", depth = 2, strict = true }

    [files]
    includes = ["**/*.yml", "!skip/**"]
    excludes = ["**/testdata/**"]

    [network]
    offline = true
    cache-directory = ".cache/actionlint"
    refetch-named-references-after = "1h30m"
"#};

const JSONC: &str = indoc! {r#"
    {
      // comment
      "$schema": "x",
      "lint": {"rules": {"preset": "all", "disable": ["glob"], "correctness": {"deprecated-commands": "warn", "job-id": false}, "conventions": {"job-timeout": {"level": "error"}, "forbidden-suppression": {"level": "on", "options": {"rules": ["job-id"], "report": "suppression"}}}}},
      "ignores": [{"rule": "job-id", "file": ".github/workflows/*.yml", "reason": "generated"}],
      "plugins": [{"name": "example", "component": "plugins/example.wasm", "options": {"exclude": ["SC2086"], "severity": "warning", "depth": 2, "strict": true}}],
      "files": {"includes": ["**/*.yml", "!skip/**"], "excludes": ["**/testdata/**"]},
      "network": {"offline": true, "cache-directory": ".cache/actionlint", "refetch-named-references-after": "1h30m"},
    }
"#};

fn assert_full_configuration(parsed: &ParsedConfigurationFile, text: &str) {
    similar_asserts::assert_eq!(actual: problem_kinds(parsed), expected: []);
    let configuration = &parsed.configuration;
    similar_asserts::assert_eq!(
        actual: configuration
            .rule_preset
            .as_ref()
            .map(|preset| preset.value),
        expected: Some(RulePreset::EveryRule)
    );
    let settings: Vec<(&str, RuleLevel, Option<RuleOptions>)> = configuration
        .rule_settings
        .iter()
        .map(|setting| {
            (
                setting.rule.value.as_str(),
                setting.level.value,
                setting.options.clone(),
            )
        })
        .collect();
    let forbidden_rules =
        configuration
            .rule_settings
            .iter()
            .find_map(|setting| match &setting.options {
                Some(RuleOptions::ForbiddenSuppression(options)) => options.rules.clone(),
                Some(
                    RuleOptions::JobTimeout(_)
                    | RuleOptions::MissingPermissions(_)
                    | RuleOptions::ExcessiveMacOsRunnerUsage(_),
                )
                | None => None,
            });
    similar_asserts::assert_eq!(
        actual: settings,
        expected: [
            ("deprecated-commands", RuleLevel::Warning, None),
            ("job-id", RuleLevel::Off, None),
            ("job-timeout", RuleLevel::Error, None),
            (
                "forbidden-suppression",
                RuleLevel::On,
                Some(RuleOptions::ForbiddenSuppression(
                    ForbiddenSuppressionOptions {
                        rules: forbidden_rules.clone(),
                        report: ForbiddenSuppressionReport::SuppressionWithoutFinding,
                    }
                ))
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: forbidden_rules
            .unwrap_or_default()
            .into_iter()
            .map(|rule| rule.value)
            .collect::<Vec<_>>(),
        expected: ["job-id"]
    );
    similar_asserts::assert_eq!(
        actual: configuration
            .disabled_rules
            .iter()
            .map(|rule| (rule.value.as_str(), slice(text, rule.span).trim_matches('"')))
            .collect::<Vec<_>>(),
        expected: [("glob", "glob")]
    );
    similar_asserts::assert_eq!(
        actual: configuration
            .ignores
            .iter()
            .map(|ignore| (
                ignore.rule.value.as_str(),
                ignore.file.as_ref().map(|file| file.value.as_str()),
                ignore.reason.as_deref(),
            ))
            .collect::<Vec<_>>(),
        expected: [("job-id", Some(".github/workflows/*.yml"), Some("generated"))]
    );
    similar_asserts::assert_eq!(
        actual: configuration
            .plugins
            .iter()
            .map(|plugin| (
                plugin.name.value.as_str(),
                plugin.component.value.as_str(),
                plugin.options.as_str()
            ))
            .collect::<Vec<_>>(),
        expected: [(
            "example",
            "plugins/example.wasm",
            r#"{"depth":2,"exclude":["SC2086"],"severity":"warning","strict":true}"#
        )]
    );
    let selection = &configuration.file_selection;
    similar_asserts::assert_eq!(actual: selection.selects_every_file(), expected: false);
    similar_asserts::assert_eq!(
        actual: [
            ".github/workflows/ci.yml",
            "skip/ci.yml",
            "a/testdata/ci.yml",
            "action.yaml",
        ]
        .map(|path| (path, selection.selects(path))),
        expected: [
            (".github/workflows/ci.yml", true),
            ("skip/ci.yml", false),
            ("a/testdata/ci.yml", false),
            ("action.yaml", false),
        ]
    );
    similar_asserts::assert_eq!(
        actual: configuration
            .network
            .offline
            .as_ref()
            .map(|offline| offline.value),
        expected: Some(true)
    );
    similar_asserts::assert_eq!(
        actual: configuration
            .network
            .cache_directory
            .as_ref()
            .map(|directory| directory.value.as_str()),
        expected: Some(".cache/actionlint")
    );
    similar_asserts::assert_eq!(
        actual: configuration
            .network
            .refetch_named_references_after
            .as_ref()
            .map(|duration| duration.value),
        expected: Some(Duration::from_secs(5400))
    );
}

#[test]
fn yaml_toml_and_jsonc_files_decode_to_the_same_settings() {
    assert_full_configuration(&parse(YAML, ConfigurationFormat::Yaml), YAML);
    assert_full_configuration(&parse(TOML, ConfigurationFormat::Toml), TOML);
    assert_full_configuration(&parse(JSONC, ConfigurationFormat::JsonWithComments), JSONC);
    assert_full_configuration(&parse(JSONC, ConfigurationFormat::Json), JSONC);
}

#[test]
fn file_names_choose_the_format_and_discovery_follows_the_go_order() {
    similar_asserts::assert_eq!(
        actual: CONFIGURATION_FILE_CANDIDATES.map(|(path, _)| path),
        expected: [
            ".github/actionlint.yaml",
            ".github/actionlint.yml",
            ".github/actionlint.json",
            ".github/actionlint.jsonc",
            ".github/actionlint.toml",
        ]
    );
    for (name, format) in [
        ("a.yaml", Some(ConfigurationFormat::Yaml)),
        ("a.YML", Some(ConfigurationFormat::Yaml)),
        ("a.json", Some(ConfigurationFormat::Json)),
        ("a.jsonc", Some(ConfigurationFormat::JsonWithComments)),
        ("a.toml", Some(ConfigurationFormat::Toml)),
        ("a.ini", None),
        ("noextension", None),
    ] {
        similar_asserts::assert_eq!(actual: ConfigurationFormat::of_file_name(name), expected: format, "{name}");
    }
    for format in [
        ConfigurationFormat::Yaml,
        ConfigurationFormat::Json,
        ConfigurationFormat::JsonWithComments,
        ConfigurationFormat::Toml,
    ] {
        similar_asserts::assert_eq!(actual: ConfigurationFormat::parse_name(format.name()), expected: Some(format));
        similar_asserts::assert_eq!(actual: format.to_string(), expected: format.name());
        similar_asserts::assert_eq!(
            actual: ConfigurationFormat::of_file_name(default_configuration_file_path(format)),
            expected: Some(format)
        );
    }
    similar_asserts::assert_eq!(
        actual: ConfigurationFormat::parse_name("yml"),
        expected: Some(ConfigurationFormat::Yaml)
    );
    similar_asserts::assert_eq!(actual: ConfigurationFormat::parse_name("ini"), expected: None);
}

#[test]
fn syntax_errors_are_typed_problems_with_spans() {
    let toml_text = "a = [";
    let toml = parse(toml_text, ConfigurationFormat::Toml);
    let toml_problems = problems_under_their_text(&toml, toml_text);
    let [(_, ConfigurationProblemKind::InvalidTomlSyntax { .. })] = toml_problems.as_slice() else {
        panic!("{:?}", toml.problems)
    };
    similar_asserts::assert_eq!(
        actual: toml
            .problems
            .iter()
            .map(|problem| (
                toml_text.get(..problem.span.start().to_usize()),
                slice(toml_text, problem.span)
            ))
            .collect::<Vec<_>>(),
        expected: [(Some("a = ["), "")]
    );
    let json_text = "{\"a\": }";
    let json = parse(json_text, ConfigurationFormat::Json);
    let json_problems = problems_under_their_text(&json, json_text);
    let [(_, ConfigurationProblemKind::InvalidJsonSyntax { .. })] = json_problems.as_slice() else {
        panic!("{:?}", json.problems)
    };
    similar_asserts::assert_eq!(
        actual: json
            .problems
            .iter()
            .map(|problem| (
                json_text.get(..problem.span.start().to_usize()),
                slice(json_text, problem.span)
            ))
            .collect::<Vec<_>>(),
        expected: [(Some("{\"a\": "), "}")]
    );
    let yaml_text = "lint: {\n";
    let yaml = parse(yaml_text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&yaml, yaml_text),
        expected: [(
            "{",
            ConfigurationProblemKind::InvalidYamlSyntax(
                YamlSyntaxProblemKind::UnterminatedFlowCollection
            )
        )]
    );
    let documents_text = indoc! {r#"
        lint: {}
        ---
        files: {}
    "#};
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(
            &parse(documents_text, ConfigurationFormat::Yaml),
            documents_text
        ),
        expected: [(
            indoc! {r#"
                ---
                files: {}"#},
            ConfigurationProblemKind::MoreThanOneYamlDocument
        )]
    );
    let duplicate_text = indoc! {r#"
        files: {}
        files: { excludes: [] }
    "#};
    let duplicate = parse(duplicate_text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: duplicate
            .problems
            .iter()
            .map(|problem| (
                duplicate_text.get(..problem.span.start().to_usize()),
                slice(duplicate_text, problem.span),
                problem.kind.clone()
            ))
            .collect::<Vec<_>>(),
        expected: [(
            Some("files: {}\n"),
            "files",
            ConfigurationProblemKind::DuplicateKey {
                key: "files".to_owned()
            }
        )]
    );
    let duplicate_json_text = "{\"files\": {}, \"files\": {\"excludes\": []}}";
    let duplicate_json = parse(duplicate_json_text, ConfigurationFormat::Json);
    similar_asserts::assert_eq!(
        actual: duplicate_json
            .problems
            .iter()
            .map(|problem| (
                duplicate_json_text.get(..problem.span.start().to_usize()),
                slice(duplicate_json_text, problem.span),
                problem.kind.clone()
            ))
            .collect::<Vec<_>>(),
        expected: [(
            Some("{\"files\": {}, "),
            "\"files\"",
            ConfigurationProblemKind::DuplicateKey {
                key: "files".to_owned()
            }
        )]
    );
    let sequence_key_text = indoc! {r#"
        ? [a]
        : b
    "#};
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(
            &parse(sequence_key_text, ConfigurationFormat::Yaml),
            sequence_key_text
        ),
        expected: [(
            "[a]",
            ConfigurationProblemKind::KeyIsNotText { found: "a list" }
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&parse("[1]", ConfigurationFormat::Json), "[1]"),
        expected: [(
            "[1]",
            ConfigurationProblemKind::UnexpectedValueType {
                path: SettingPath::root(),
                expected: ExpectedValue::Mapping,
                found: "a list",
            }
        )]
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parse("", ConfigurationFormat::Yaml)),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parse("null", ConfigurationFormat::Json)),
        expected: []
    );
}

#[test]
fn yaml_aliases_resolve_to_their_anchored_nodes() {
    let text = indoc! {r#"
        x: &ignore
          rule: job-id
          job: build
        ignores:
          - *ignore
          - *missing
    "#};
    let parsed = parse(text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: parsed
            .configuration
            .ignores
            .iter()
            .map(|ignore| (ignore.rule.value.as_str(), ignore.job.as_deref()))
            .collect::<Vec<_>>(),
        expected: [("job-id", Some("build"))]
    );
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&parsed, text),
        expected: [
            (
                "*missing",
                ConfigurationProblemKind::InvalidYamlSyntax(YamlSyntaxProblemKind::UndefinedAlias {
                    name: "missing".to_owned()
                })
            ),
            (
                "*missing",
                ConfigurationProblemKind::UnresolvableYamlAlias {
                    name: "missing".to_owned()
                }
            ),
            (
                "x",
                ConfigurationProblemKind::UnknownKey { path: path(&["x"]) }
            ),
        ]
    );
}

#[test]
fn unknown_keys_warn_at_the_top_level_and_fail_below_it() {
    let parsed = parse(
        indoc! {r#"
            mystery: 1
            lint:
              mystery: 1
              rules:
                mystery: 1
                correctness:
                  job-id: { level: on, mystery: 1 }
            files: { mystery: [] }
            network: { mystery: 1 }
            ignores: [{ rule: job-id, job: a, mystery: 1 }]
            plugins: [{ name: a, component: b, mystery: 1 }]
        "#},
        ConfigurationFormat::Yaml,
    );
    let unknown: Vec<(String, ConfigurationProblemSeverity)> = parsed
        .problems
        .iter()
        .map(|problem| match &problem.kind {
            ConfigurationProblemKind::UnknownKey { path } => {
                (path.to_string(), problem.kind.severity())
            }
            other @ (ConfigurationProblemKind::InvalidYamlSyntax(_)
            | ConfigurationProblemKind::InvalidJsonSyntax { .. }
            | ConfigurationProblemKind::InvalidTomlSyntax { .. }
            | ConfigurationProblemKind::MoreThanOneYamlDocument
            | ConfigurationProblemKind::UnresolvableYamlAlias { .. }
            | ConfigurationProblemKind::TruncatedYamlTree
            | ConfigurationProblemKind::YamlAliasExpansionBudgetExceeded
            | ConfigurationProblemKind::KeyIsNotText { .. }
            | ConfigurationProblemKind::DuplicateKey { .. }
            | ConfigurationProblemKind::UnsupportedSetting { .. }
            | ConfigurationProblemKind::UnexpectedValueType { .. }
            | ConfigurationProblemKind::UnknownChoice { .. }
            | ConfigurationProblemKind::MissingRequiredKey { .. }
            | ConfigurationProblemKind::EmptyText { .. }
            | ConfigurationProblemKind::EmptyList { .. }
            | ConfigurationProblemKind::InvalidFilePattern { .. }
            | ConfigurationProblemKind::IgnoreWithoutLocationSelector { .. }
            | ConfigurationProblemKind::InvalidDuration { .. }
            | ConfigurationProblemKind::UnknownRule { .. }
            | ConfigurationProblemKind::UnknownRuleCode { .. }
            | ConfigurationProblemKind::CodeSettingOfADisabledRule { .. }
            | ConfigurationProblemKind::InvalidRunnerLabelPattern { .. }
            | ConfigurationProblemKind::InvalidLocalActionDirectory { .. }
            | ConfigurationProblemKind::DuplicateLocalActionDirectory { .. }
            | ConfigurationProblemKind::InvalidTimeoutMinutes { .. }
            | ConfigurationProblemKind::InvalidPositiveWholeNumber { .. }
            | ConfigurationProblemKind::InvalidServerVersion { .. }
            | ConfigurationProblemKind::InvalidDayCount { .. }
            | ConfigurationProblemKind::DuplicateLifecyclePolicy { .. }
            | ConfigurationProblemKind::NotExactlyOneKey { .. }
            | ConfigurationProblemKind::TimeoutMinimumAboveMaximum { .. }
            | ConfigurationProblemKind::InvalidScriptLanguage { .. }
            | ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions { .. }
            | ConfigurationProblemKind::UnknownShellOption { .. }
            | ConfigurationProblemKind::DuplicateShellCommand { .. }) => {
                panic!("unexpected {other:?}")
            }
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: unknown,
        expected: [
            ("mystery".to_owned(), ConfigurationProblemSeverity::Warning),
            (
                "lint.mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
            (
                "lint.rules.mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
            (
                "lint.rules.correctness.job-id.mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
            (
                "files.mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
            (
                "network.mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
            (
                "ignores[0].mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
            (
                "plugins[0].mystery".to_owned(),
                ConfigurationProblemSeverity::Error
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: parsed.problems[0].kind.code(), expected: "unknown-configuration-key");
}

#[test]
fn settings_of_the_go_format_without_an_implementation_are_unsupported() {
    let parsed = parse(
        indoc! {r#"
            extends: [a.yml]
            repository: { runners: [x] }
            output: { formats: [json] }
            tools: { shellcheck: false }
            local-actions: { ./a: ./b }
            self-hosted-runner: { labels: [x] }
            config-variables: [A]
            paths: { a: { ignore: [x] } }
            overrides: [{ includes: [a] }]
            policy: { require-commit-hash: true }
            config-secrets: [A]
            assume-default-permissions: read
            lint:
              enabled: false
              experimental: true
              lifecycle: { policies: [] }
              dependencies: { fail-on-all: true }
              message-ignores: { a: [b] }
              rules:
                security: warn
                correctness:
                  preset: all
                  level: warn
                  job-id: { level: on, options: { a: 1 } }
            network: { metadata-mirrors: { services: [] } }
            plugins:
              - owner/repo@v1.0.0
              - { name: owner/repo, version: v1.0.0 }
            config-variables-empty-is-unknown: 1
            repository-empty: {}
        "#},
        ConfigurationFormat::Yaml,
    );
    let unsupported: Vec<(String, UnsupportedSettingReason)> = parsed
        .problems
        .iter()
        .filter_map(|problem| match &problem.kind {
            ConfigurationProblemKind::UnsupportedSetting { path, reason } => {
                similar_asserts::assert_eq!(
                    actual: problem.kind.severity(),
                    expected: ConfigurationProblemSeverity::UnsupportedSetting
                );
                similar_asserts::assert_eq!(actual: problem.kind.code(), expected: "unsupported-configuration-setting");
                Some((path.to_string(), *reason))
            }
            ConfigurationProblemKind::InvalidYamlSyntax(_)
            | ConfigurationProblemKind::InvalidJsonSyntax { .. }
            | ConfigurationProblemKind::InvalidTomlSyntax { .. }
            | ConfigurationProblemKind::MoreThanOneYamlDocument
            | ConfigurationProblemKind::UnresolvableYamlAlias { .. }
            | ConfigurationProblemKind::TruncatedYamlTree
            | ConfigurationProblemKind::YamlAliasExpansionBudgetExceeded
            | ConfigurationProblemKind::KeyIsNotText { .. }
            | ConfigurationProblemKind::DuplicateKey { .. }
            | ConfigurationProblemKind::UnknownKey { .. }
            | ConfigurationProblemKind::UnexpectedValueType { .. }
            | ConfigurationProblemKind::UnknownChoice { .. }
            | ConfigurationProblemKind::MissingRequiredKey { .. }
            | ConfigurationProblemKind::EmptyText { .. }
            | ConfigurationProblemKind::EmptyList { .. }
            | ConfigurationProblemKind::InvalidFilePattern { .. }
            | ConfigurationProblemKind::IgnoreWithoutLocationSelector { .. }
            | ConfigurationProblemKind::InvalidDuration { .. }
            | ConfigurationProblemKind::UnknownRule { .. }
            | ConfigurationProblemKind::UnknownRuleCode { .. }
            | ConfigurationProblemKind::CodeSettingOfADisabledRule { .. }
            | ConfigurationProblemKind::InvalidRunnerLabelPattern { .. }
            | ConfigurationProblemKind::InvalidLocalActionDirectory { .. }
            | ConfigurationProblemKind::DuplicateLocalActionDirectory { .. }
            | ConfigurationProblemKind::InvalidTimeoutMinutes { .. }
            | ConfigurationProblemKind::InvalidPositiveWholeNumber { .. }
            | ConfigurationProblemKind::InvalidServerVersion { .. }
            | ConfigurationProblemKind::InvalidDayCount { .. }
            | ConfigurationProblemKind::DuplicateLifecyclePolicy { .. }
            | ConfigurationProblemKind::NotExactlyOneKey { .. }
            | ConfigurationProblemKind::TimeoutMinimumAboveMaximum { .. }

            | ConfigurationProblemKind::InvalidScriptLanguage { .. }

            | ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions { .. }

            | ConfigurationProblemKind::UnknownShellOption { .. }

            | ConfigurationProblemKind::DuplicateShellCommand { .. } => None,
        })
        .collect();
    let not_implemented = UnsupportedSettingReason::NotImplemented;
    let groups = UnsupportedSettingReason::RuleGroupsNotImplemented;
    let registry = UnsupportedSettingReason::RegistryPluginsNotImplemented;
    similar_asserts::assert_eq!(
        actual: unsupported,
        expected: [
            ("extends".to_owned(), not_implemented),
            ("output".to_owned(), not_implemented),
            ("tools".to_owned(), not_implemented),
            ("config-variables".to_owned(), not_implemented),
            ("paths".to_owned(), not_implemented),
            ("overrides".to_owned(), not_implemented),
            ("policy".to_owned(), not_implemented),
            ("config-secrets".to_owned(), not_implemented),
            ("assume-default-permissions".to_owned(), not_implemented),
            ("lint.enabled".to_owned(), not_implemented),
            ("lint.experimental".to_owned(), not_implemented),
            ("lint.dependencies".to_owned(), not_implemented),
            ("lint.message-ignores".to_owned(), not_implemented),
            ("lint.rules.security".to_owned(), groups),
            ("lint.rules.correctness.preset".to_owned(), groups),
            ("lint.rules.correctness.level".to_owned(), groups),
            (
                "lint.rules.correctness.job-id.options".to_owned(),
                UnsupportedSettingReason::RuleOptionsNotImplemented
            ),
            ("network.metadata-mirrors".to_owned(), not_implemented),
            ("plugins[0]".to_owned(), registry),
            ("plugins[1]".to_owned(), registry),
        ]
    );
    let empty = parse(
        indoc! {r#"
            repository: {}
            config-variables: []
            plugins: []
            tools: null
        "#},
        ConfigurationFormat::Yaml,
    );
    similar_asserts::assert_eq!(actual: problem_kinds(&empty), expected: []);
}

#[test]
fn invalid_values_name_the_setting_and_the_expected_value() {
    let parsed = parse(
        indoc! {r#"
            lint:
              rules:
                preset: most
                disable: glob
                correctness:
                  job-id: loud
                  step-id: 3
                  glob: { options: {} }
                conventions:
                  forbidden-suppression: { level: on, options: { report: some } }
                security: []
            ignores:
              - { file: a }
              - { rule: job-id }
              - { rule: job-id, file: "[" }
              - { rule: "", job: a }
              - 3
            plugins:
              - { component: a.wasm }
              - { name: a }
              - 3
              - { name: b, component: b.wasm, options: [exclude] }
            files: { includes: ["["], excludes: 3 }
            network: { offline: yes-please, refetch-named-references-after: soon, cache-directory: 3 }
        "#},
        ConfigurationFormat::Yaml,
    );
    let described: Vec<String> = parsed
        .problems
        .iter()
        .map(|problem| {
            similar_asserts::assert_eq!(actual: problem.kind.severity(), expected: ConfigurationProblemSeverity::Error);
            similar_asserts::assert_eq!(actual: problem.kind.code(), expected: "invalid-configuration-value");
            match &problem.kind {
                ConfigurationProblemKind::UnknownChoice { path, value, .. } => {
                    format!("choice {path} {value}")
                }
                ConfigurationProblemKind::UnexpectedValueType {
                    path,
                    expected,
                    found,
                } => format!("type {path} {expected:?} {found}"),
                ConfigurationProblemKind::MissingRequiredKey { path, key } => {
                    format!("missing {path} {key}")
                }
                ConfigurationProblemKind::IgnoreWithoutLocationSelector { path } => {
                    format!("selectorless {path}")
                }
                ConfigurationProblemKind::InvalidFilePattern { path, pattern, .. } => {
                    format!("pattern {path} {pattern}")
                }
                ConfigurationProblemKind::EmptyText { path } => format!("empty {path}"),
                ConfigurationProblemKind::InvalidDuration { path, text } => {
                    format!("duration {path} {text}")
                }
                other @ (ConfigurationProblemKind::InvalidYamlSyntax(_)
                | ConfigurationProblemKind::InvalidJsonSyntax { .. }
                | ConfigurationProblemKind::InvalidTomlSyntax { .. }
                | ConfigurationProblemKind::MoreThanOneYamlDocument
                | ConfigurationProblemKind::UnresolvableYamlAlias { .. }
                | ConfigurationProblemKind::TruncatedYamlTree
                | ConfigurationProblemKind::YamlAliasExpansionBudgetExceeded
                | ConfigurationProblemKind::KeyIsNotText { .. }
                | ConfigurationProblemKind::DuplicateKey { .. }
                | ConfigurationProblemKind::UnknownKey { .. }
                | ConfigurationProblemKind::UnsupportedSetting { .. }
                | ConfigurationProblemKind::EmptyList { .. }
                | ConfigurationProblemKind::UnknownRule { .. }
                | ConfigurationProblemKind::UnknownRuleCode { .. }
                | ConfigurationProblemKind::CodeSettingOfADisabledRule { .. }
                | ConfigurationProblemKind::InvalidRunnerLabelPattern { .. }
                | ConfigurationProblemKind::InvalidLocalActionDirectory { .. }
                | ConfigurationProblemKind::DuplicateLocalActionDirectory { .. }
                | ConfigurationProblemKind::InvalidTimeoutMinutes { .. }
                | ConfigurationProblemKind::InvalidPositiveWholeNumber { .. }
                | ConfigurationProblemKind::InvalidServerVersion { .. }
                | ConfigurationProblemKind::InvalidDayCount { .. }
                | ConfigurationProblemKind::DuplicateLifecyclePolicy { .. }
                | ConfigurationProblemKind::NotExactlyOneKey { .. }
                | ConfigurationProblemKind::TimeoutMinimumAboveMaximum { .. }

                | ConfigurationProblemKind::InvalidScriptLanguage { .. }

                | ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions { .. }

                | ConfigurationProblemKind::UnknownShellOption { .. }

                | ConfigurationProblemKind::DuplicateShellCommand { .. }) => {
                    panic!("unexpected {other:?}")
                }
            }
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            "choice lint.rules.preset most",
            "type lint.rules.disable List a string",
            "choice lint.rules.correctness.job-id loud",
            "type lint.rules.correctness.step-id RuleLevel a number",
            "missing lint.rules.correctness.glob level",
            "choice lint.rules.conventions.forbidden-suppression.options.report some",
            "type lint.rules.security Mapping a list",
            "missing ignores[0] rule",
            "selectorless ignores[1]",
            "pattern ignores[2].file [",
            "empty ignores[3].rule",
            "missing ignores[3] rule",
            "type ignores[4] Mapping a number",
            "missing plugins[0] name",
            "missing plugins[1] component",
            "type plugins[2] TextOrMapping a number",
            "type plugins[3].options Mapping a list",
            "pattern files.includes[0] [",
            "type files.excludes List a number",
            "type network.offline Boolean a string",
            "duration network.refetch-named-references-after soon",
            "type network.cache-directory Text a number",
        ]
    );
}

#[test]
fn durations_read_days_hours_minutes_and_seconds() {
    similar_asserts::assert_eq!(
        actual: parse_duration("1d2h3m4s"),
        expected: Some(Duration::from_secs(93_784))
    );
    similar_asserts::assert_eq!(actual: parse_duration("90s"), expected: Some(Duration::from_secs(90)));
    similar_asserts::assert_eq!(actual: parse_duration("0s"), expected: Some(Duration::ZERO));
    for invalid in ["", "5", "h", "1w", "1h5", "99999999999999999999d"] {
        similar_asserts::assert_eq!(actual: parse_duration(invalid), expected: None, "{invalid}");
    }
    similar_asserts::assert_eq!(actual: duration_text(Duration::from_secs(93_784)), expected: "1d2h3m4s");
    similar_asserts::assert_eq!(actual: duration_text(Duration::from_secs(86_400)), expected: "1d");
    similar_asserts::assert_eq!(actual: duration_text(Duration::ZERO), expected: "0s");
}

#[test]
fn rule_levels_and_presets_have_go_spellings() {
    for level in [
        RuleLevel::Default,
        RuleLevel::Off,
        RuleLevel::On,
        RuleLevel::Information,
        RuleLevel::Warning,
        RuleLevel::Error,
    ] {
        similar_asserts::assert_eq!(actual: RuleLevel::parse(level.name()), expected: Some(level));
    }
    for preset in [
        RulePreset::Recommended,
        RulePreset::EveryRule,
        RulePreset::NoRule,
    ] {
        similar_asserts::assert_eq!(actual: RulePreset::parse(preset.name()), expected: Some(preset));
    }
    let parsed = parse(
        indoc! {r#"
            lint:
              rules:
                correctness:
                  job-id: true
                  step-id: null
                  glob: { level: null }
        "#},
        ConfigurationFormat::Yaml,
    );
    let levels: Vec<RuleLevel> = parsed
        .configuration
        .rule_settings
        .iter()
        .map(|setting| setting.level.value)
        .collect();
    similar_asserts::assert_eq!(
        actual: levels,
        expected: [RuleLevel::On, RuleLevel::Default, RuleLevel::Default]
    );
}

fn rule(name: &str) -> RuleId {
    RuleId::new(name).unwrap()
}

fn declared_rule(name: &str, codes: &[&str]) -> RuleDeclaration {
    RuleDeclaration::new(
        rule(name),
        "a rule of this test",
        "Job",
        codes
            .iter()
            .map(|code| DeclaredCode::new(DiagnosticCode::new(code).unwrap(), Severity::Error))
            .collect(),
        Vec::new(),
    )
    .unwrap()
}

fn declarations_with_an_opt_in_rule() -> (Vec<RuleDeclaration>, RuleEnablement) {
    (
        vec![
            declared_rule("job-id", &["invalid-job-id"]),
            declared_rule("step-id", &["invalid-step-id"]),
            declared_rule("glob", &["invalid-glob"]),
            declared_rule("opt-in", &["opted-in"]),
        ],
        RuleEnablement::every_rule_enabled().with_state(rule("opt-in"), RuleState::Disabled),
    )
}

fn rule_states(
    enablement: &RuleEnablement,
    names: &[&'static str],
) -> Vec<(&'static str, RuleState)> {
    names
        .iter()
        .map(|name| (*name, enablement.state_of(&rule(name))))
        .collect()
}

#[test]
fn a_code_that_is_off_by_default_comes_on_by_its_own_name_or_with_every_rule() {
    let declarations = vec![
        RuleDeclaration::new(
            rule("pasted-values"),
            "Report pasted values",
            "Step",
            vec![
                DeclaredCode::declaring(&RuleCode::new("untrusted", Severity::Error)).unwrap(),
                DeclaredCode::declaring(
                    &RuleCode::new("secret", Severity::Error)
                        .disabled_until_the_configuration_enables_it(),
                )
                .unwrap(),
            ],
            Vec::new(),
        )
        .unwrap(),
    ];
    let states = |text: &str| {
        let parsed = parse(text, ConfigurationFormat::Yaml);
        let resolved = resolve_lint_settings(
            &parsed.configuration,
            SourceId::new(0),
            &declarations,
            GO_RULE_NAMES,
            &RuleEnablement::defaults_declared_by(&declarations),
        );
        ["untrusted", "secret"].map(|code| {
            resolved
                .enablement
                .state_of_code(&rule("pasted-values"), &DiagnosticCode::new(code).unwrap())
                .is_enabled()
        })
    };
    for (rules, expected) in [
        ("{}", [true, false]),
        ("{ preset: recommended }", [true, false]),
        ("{ preset: all }", [true, true]),
        ("{ preset: none }", [false, false]),
        (
            "{ preset: none, security: { pasted-values: on } }",
            [true, false],
        ),
        ("{ security: { pasted-values: on } }", [true, false]),
        ("{ security: { pasted-values/secret: on } }", [true, true]),
        (
            "{ security: { pasted-values/secret: default } }",
            [true, false],
        ),
        (
            "{ preset: all, security: { pasted-values/secret: default } }",
            [true, true],
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: states(&format!("lint: {{ rules: {rules} }}")),
            expected: expected,
            "{rules}"
        );
    }
}

#[test]
fn lint_settings_resolve_presets_levels_disables_ignores_and_permission() {
    let (declarations, defaults) = declarations_with_an_opt_in_rule();
    let resolve = |text: &str| {
        let parsed = parse(text, ConfigurationFormat::Yaml);
        similar_asserts::assert_eq!(actual: problem_kinds(&parsed), expected: [], "{text}");
        resolve_lint_settings(
            &parsed.configuration,
            SourceId::new(7),
            &declarations,
            GO_RULE_NAMES,
            &defaults,
        )
    };

    let every_rule_text = indoc! {r#"
        lint:
          rules:
            preset: all
            correctness:
              job-id: warn
              step-id: ~
              opt-in: default
            conventions:
              forbidden-suppression:
                level: on
                options: { rules: [job-id], report: suppression }
            disable: [glob]
        ignores:
          - rule: job-id
            file: .github/workflows/*.yml
    "#};
    let resolved = resolve(every_rule_text);
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    similar_asserts::assert_eq!(
        actual: rule_states(
            &resolved.enablement,
            &["job-id", "step-id", "glob", "opt-in", "unused-suppression"]
        ),
        expected: [
            ("job-id", RuleState::EnabledWithSeverity(Severity::Warning)),
            ("step-id", RuleState::Enabled),
            ("glob", RuleState::Disabled),
            ("opt-in", RuleState::Enabled),
            ("unused-suppression", RuleState::Enabled),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved.permission,
        expected: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(vec![RuleCheck::WholeRule {
                rule: rule("job-id")
            }]),
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding,
        }
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .configured_ignores
            .iter()
            .map(|ignore| (
                ignore.declared_at.source,
                slice(every_rule_text, ignore.declared_at.span),
                ignore.selector.clone()
            ))
            .collect::<Vec<_>>(),
        expected: [(
            SourceId::new(7),
            indoc! {r#"
                rule: job-id
                    file: .github/workflows/*.yml"#},
            SuppressionSelector::WholeRule {
                rule: rule("job-id")
            }
        )]
    );

    let no_rule_text = "lint: { rules: { preset: none, correctness: { job-id: default } } }";
    let resolved = resolve(no_rule_text);
    similar_asserts::assert_eq!(
        actual: rule_states(&resolved.enablement, &["job-id", "step-id", "opt-in"]),
        expected: [
            ("job-id", RuleState::Disabled),
            ("step-id", RuleState::Disabled),
            ("opt-in", RuleState::Disabled),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .rule_state_origins
            .iter()
            .map(|(rule, span)| (rule.as_str(), slice(no_rule_text, *span)))
            .collect::<Vec<_>>(),
        expected: [
            ("forbidden-suppression", "none"),
            ("glob", "none"),
            ("inline-suppression", "none"),
            ("job-id", "default"),
            ("opt-in", "none"),
            ("step-id", "none"),
            ("unused-suppression", "none"),
        ]
    );

    let resolved = resolve(
        "lint: { rules: { preset: recommended, conventions: { forbidden-suppression: { level: warn, options: { report: violation } } }, correctness: { step-id: info } } }",
    );
    similar_asserts::assert_eq!(
        actual: rule_states(&resolved.enablement, &["job-id", "step-id", "opt-in"]),
        expected: [
            ("job-id", RuleState::Enabled),
            ("step-id", RuleState::EnabledWithSeverity(Severity::Information)),
            ("opt-in", RuleState::Disabled),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved.permission,
        expected: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::EveryRule,
            reporting: ForbiddenSuppressionReporting::KeepFindingWithoutReport,
        }
    );

    let resolved = resolve("lint: { rules: { conventions: { forbidden-suppression: on } } }");
    similar_asserts::assert_eq!(
        actual: resolved.permission,
        expected: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::EveryRule,
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding,
        }
    );

    let resolved = resolve("lint: { rules: { conventions: { forbidden-suppression: off } } }");
    similar_asserts::assert_eq!(
        actual: resolved.permission,
        expected: SuppressionPermission::Allowed
    );
    similar_asserts::assert_eq!(
        actual: rule_states(&resolved.enablement, &["forbidden-suppression"]),
        expected: [("forbidden-suppression", RuleState::Disabled)]
    );
}

fn declared_rule_with_code_family(name: &str, prefix: &str) -> RuleDeclaration {
    RuleDeclaration::new(
        rule(name),
        "a rule of this test that wraps a tool",
        "RunStep",
        Vec::new(),
        vec![DeclaredCodeFamily {
            prefix: prefix.to_owned(),
        }],
    )
    .unwrap()
}

#[test]
fn a_code_of_a_code_family_takes_a_level_a_disable_and_an_ignore_and_a_non_member_is_unknown() {
    let declarations = [declared_rule_with_code_family("shellcheck", "SC")];
    let text = indoc! {r#"
        lint:
          rules:
            external:
              shellcheck/SC2086: warn
              shellcheck/SC2016: default
              shellcheck/SC20x5: error
            disable: [shellcheck/SC2034, shellcheck/shellcheck-error]
        ignores:
          - { rule: shellcheck/SC2164, job: a }
    "#};
    let parsed = parse(text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(actual: problem_kinds(&parsed), expected: []);
    let resolved = resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(1),
        &declarations,
        GO_RULE_NAMES,
        &RuleEnablement::every_rule_enabled(),
    );
    let code = |name: &str| DiagnosticCode::new(name).unwrap();
    let code_states: Vec<(&str, RuleState)> = ["SC2086", "SC2016", "SC2034", "SC2046"]
        .into_iter()
        .map(|name| {
            (
                name,
                resolved
                    .enablement
                    .state_of_code(&rule("shellcheck"), &code(name)),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: code_states,
        expected: [
            ("SC2086", RuleState::EnabledWithSeverity(Severity::Warning)),
            ("SC2016", RuleState::Enabled),
            ("SC2034", RuleState::Disabled),
            ("SC2046", RuleState::Enabled),
        ]
    );
    similar_asserts::assert_eq!(
        actual: rule_states(&resolved.enablement, &["shellcheck"]),
        expected: [("shellcheck", RuleState::Enabled)]
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .code_state_origins
            .iter()
            .map(|((rule, code), span)| (rule.as_str(), code.as_str(), slice(text, *span)))
            .collect::<Vec<_>>(),
        expected: [
            ("shellcheck", "SC2016", "default"),
            ("shellcheck", "SC2034", "shellcheck/SC2034"),
            ("shellcheck", "SC2086", "warn"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .configured_ignores
            .iter()
            .map(|ignore| ignore.selector.clone())
            .collect::<Vec<_>>(),
        expected: [SuppressionSelector::OneCode {
            rule: rule("shellcheck"),
            code: code("SC2164"),
        }]
    );
    let unknown_code = |text: &str, path: SettingPath, code: &str| {
        (
            text.to_owned(),
            ConfigurationProblemKind::UnknownRuleCode {
                path,
                rule: "shellcheck".to_owned(),
                code: code.to_owned(),
            },
        )
    };
    similar_asserts::assert_eq!(
        actual: resolved
            .problems
            .iter()
            .map(|problem| (slice(text, problem.span).to_owned(), problem.kind.clone()))
            .collect::<Vec<_>>(),
        expected: [
            unknown_code(
                "shellcheck/SC20x5",
                path(&["lint", "rules", "external", "shellcheck/SC20x5"]),
                "SC20x5"
            ),
            unknown_code(
                "shellcheck/shellcheck-error",
                path(&["lint", "rules", "disable"]).index(1),
                "shellcheck-error"
            ),
        ]
    );
}

#[test]
fn a_code_setting_that_enables_a_code_of_a_rule_that_stays_off_warns_and_leaves_the_code_off() {
    let (declarations, defaults) = declarations_with_an_opt_in_rule();
    let resolve = |text: &str| {
        let parsed = parse(text, ConfigurationFormat::Yaml);
        similar_asserts::assert_eq!(actual: problem_kinds(&parsed), expected: [], "{text}");
        resolve_lint_settings(
            &parsed.configuration,
            SourceId::new(1),
            &declarations,
            GO_RULE_NAMES,
            &defaults,
        )
    };
    let text = include_str!("fixtures/code-settings-of-rules-that-stay-off.yaml");
    let resolved = resolve(text);
    similar_asserts::assert_eq!(
        actual: resolved
            .problems
            .iter()
            .map(|problem| (
                slice(text, problem.span),
                problem.kind.clone(),
                problem.kind.severity(),
                problem.kind.code()
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                "error",
                ConfigurationProblemKind::CodeSettingOfADisabledRule {
                    path: path(&["lint", "rules", "correctness", "job-id/invalid-job-id"]),
                    rule: "job-id".to_owned(),
                    code: "invalid-job-id".to_owned(),
                },
                ConfigurationProblemSeverity::Warning,
                "code-setting-of-a-disabled-rule"
            ),
            (
                "warn",
                ConfigurationProblemKind::CodeSettingOfADisabledRule {
                    path: path(&["lint", "rules", "correctness", "opt-in/opted-in"]),
                    rule: "opt-in".to_owned(),
                    code: "opted-in".to_owned(),
                },
                ConfigurationProblemSeverity::Warning,
                "code-setting-of-a-disabled-rule"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .enablement
            .state_of_code(&rule("opt-in"), &DiagnosticCode::new("opted-in").unwrap()),
        expected: RuleState::Disabled
    );

    let resolved = resolve(include_str!(
        "fixtures/code-setting-of-an-enabled-opt-in-rule.yaml"
    ));
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    similar_asserts::assert_eq!(
        actual: resolved
            .enablement
            .state_of_code(&rule("opt-in"), &DiagnosticCode::new("opted-in").unwrap()),
        expected: RuleState::EnabledWithSeverity(Severity::Warning)
    );
}

fn unknown_rule<'name>(
    name: &'name str,
    path: SettingPath,
    closest: Option<&str>,
) -> (
    &'name str,
    ConfigurationProblemKind,
    ConfigurationProblemSeverity,
    &'static str,
) {
    (
        name,
        ConfigurationProblemKind::UnknownRule {
            path,
            name: name.to_owned(),
            closest: closest.map(str::to_owned),
        },
        ConfigurationProblemSeverity::Warning,
        "unknown-configured-rule",
    )
}

#[test]
fn unknown_rules_and_codes_warn_and_suggest_the_closest_rule() {
    let (declarations, defaults) = declarations_with_an_opt_in_rule();
    let text = indoc! {r#"
        lint:
          rules:
            correctness:
              job-ids: off
              a-rule-far-from-every-name: off
            conventions:
              forbidden-suppression: { level: on, options: { rules: [stepid] } }
            disable: [globb]
        ignores:
          - { rule: job-id/no-such-code, job: a }
          - { rule: ruff, job: a }
          - { rule: job-id/invalid-job-id, job: a }
          - { rule: nope/code, job: a }
          - { rule: id, job: a }
    "#};
    let parsed = parse(text, ConfigurationFormat::Yaml);
    let resolved = resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(1),
        &declarations,
        GO_RULE_NAMES,
        &defaults,
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .problems
            .iter()
            .map(|problem| (
                slice(text, problem.span),
                problem.kind.clone(),
                problem.kind.severity(),
                problem.kind.code()
            ))
            .collect::<Vec<_>>(),
        expected: [
            unknown_rule(
                "job-ids",
                path(&["lint", "rules", "correctness", "job-ids"]),
                Some("job-id")
            ),
            unknown_rule(
                "a-rule-far-from-every-name",
                path(&["lint", "rules", "correctness", "a-rule-far-from-every-name"]),
                None
            ),
            unknown_rule(
                "stepid",
                path(&["lint", "rules", "conventions", "forbidden-suppression", "options", "rules"])
                    .index(0),
                Some("step-id")
            ),
            unknown_rule(
                "globb",
                path(&["lint", "rules", "disable"]).index(0),
                Some("glob")
            ),
            (
                "job-id/no-such-code",
                ConfigurationProblemKind::UnknownRuleCode {
                    path: path(&["ignores"]).index(0).key("rule"),
                    rule: "job-id".to_owned(),
                    code: "no-such-code".to_owned(),
                },
                ConfigurationProblemSeverity::Warning,
                "unknown-configured-rule"
            ),
            unknown_rule("ruff", path(&["ignores"]).index(1).key("rule"), None),
            (
                "nope/code",
                ConfigurationProblemKind::UnknownRule {
                    path: path(&["ignores"]).index(3).key("rule"),
                    name: "nope".to_owned(),
                    closest: None,
                },
                ConfigurationProblemSeverity::Warning,
                "unknown-configured-rule"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .configured_ignores
            .iter()
            .map(|ignore| (ignore.selector.text(), ignore.selector.clone()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "job-id/invalid-job-id".to_owned(),
                SuppressionSelector::OneCode {
                    rule: rule("job-id"),
                    code: DiagnosticCode::new("invalid-job-id").unwrap(),
                }
            ),
            (
                "id".to_owned(),
                SuppressionSelector::GoRule {
                    go_rule: "id".to_owned(),
                    checks: vec![
                        RuleCheck::WholeRule {
                            rule: rule("job-id")
                        },
                        RuleCheck::WholeRule {
                            rule: rule("step-id")
                        },
                    ],
                }
            ),
        ]
    );
}

#[test]
fn toml_date_times_and_floats_have_their_own_kinds() {
    let parsed = parse(
        indoc! {r#"
            files = 1979-05-27
            network = 1.5
        "#},
        ConfigurationFormat::Toml,
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parsed),
        expected: [
            ConfigurationProblemKind::UnexpectedValueType {
                path: path(&["files"]),
                expected: ExpectedValue::Mapping,
                found: "a date-time",
            },
            ConfigurationProblemKind::UnexpectedValueType {
                path: path(&["network"]),
                expected: ExpectedValue::Mapping,
                found: "a number",
            },
        ]
    );
    let booleans = parse("files: true\n", ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: problem_kinds(&booleans),
        expected: [ConfigurationProblemKind::UnexpectedValueType {
            path: path(&["files"]),
            expected: ExpectedValue::Mapping,
            found: "a boolean",
        }]
    );
    similar_asserts::assert_eq!(actual: SettingPath::root().index(2).key("a").to_string(), expected: "[2].a");
}

fn runner_label_patterns(parsed: &ParsedConfigurationFile) -> Option<Vec<String>> {
    match &parsed.configuration.repository.runner_labels {
        RepositoryRunnerLabels::Undeclared => None,
        RepositoryRunnerLabels::Declared(patterns) => Some(
            patterns
                .iter()
                .map(|pattern| pattern.text().to_owned())
                .collect(),
        ),
    }
}

/// The legacy key moves to `repository.runners`.
///
/// - [`repository_migration.go`, line 85][runner-migration]
///
/// [runner-migration]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/repository_migration.go#L85
#[test]
fn legacy_self_hosted_runner_labels_join_repository_runners() {
    let both = parse(
        indoc! {r#"
            self-hosted-runner:
              labels: [legacy-*]
              mystery: 1
            repository:
              runners: [modern]
        "#},
        ConfigurationFormat::Yaml,
    );
    similar_asserts::assert_eq!(
        actual: runner_label_patterns(&both),
        expected: Some(vec!["modern".to_owned(), "legacy-*".to_owned()])
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&both),
        expected: [ConfigurationProblemKind::UnknownKey {
            path: path(&["self-hosted-runner", "mystery"])
        }]
    );
    similar_asserts::assert_eq!(
        actual: both.problems[0].kind.severity(),
        expected: ConfigurationProblemSeverity::Warning
    );
    let legacy_only = parse(
        "self-hosted-runner: {labels: []}\n",
        ConfigurationFormat::Yaml,
    );
    similar_asserts::assert_eq!(actual: runner_label_patterns(&legacy_only), expected: Some(Vec::new()));
    for undeclared in [
        "self-hosted-runner: null\n",
        "self-hosted-runner: {}\n",
        "{}\n",
    ] {
        similar_asserts::assert_eq!(
            actual: runner_label_patterns(&parse(undeclared, ConfigurationFormat::Yaml)),
            expected: None,
            "{undeclared}"
        );
    }
    let nested_unknown = parse("repository: {mystery: 1}\n", ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: nested_unknown.problems[0].kind.severity(),
        expected: ConfigurationProblemSeverity::Error
    );
}

#[test]
fn local_actions_normalize_both_directories() {
    let parsed = parse(
        indoc! {r#"
            local-actions:
              ./generated/: $/actions/./source
              $/root: ./
        "#},
        ConfigurationFormat::Yaml,
    );
    similar_asserts::assert_eq!(actual: problem_kinds(&parsed), expected: []);
    let sources: Vec<(String, String)> = parsed
        .configuration
        .local_actions
        .iter()
        .map(|source| {
            (
                source.action_directory.value.clone(),
                source.source_directory.value.clone(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: sources,
        expected: [
            ("generated".to_owned(), "actions/source".to_owned()),
            ("root".to_owned(), String::new()),
        ]
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parse(
            indoc! {r#"
                local-actions:
                  ./a\b: ./c
            "#},
            ConfigurationFormat::Yaml
        )),
        expected: [ConfigurationProblemKind::InvalidLocalActionDirectory {
            path: path(&["local-actions", "./a\\b"]),
            directory: "./a\\b".to_owned(),
            defect: LocalActionDirectoryDefect::NotLiteral,
        }]
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parse(
            indoc! {r#"
                local-actions:
                  .//a: ./c
            "#},
            ConfigurationFormat::Yaml
        )),
        expected: [ConfigurationProblemKind::InvalidLocalActionDirectory {
            path: path(&["local-actions", ".//a"]),
            directory: ".//a".to_owned(),
            defect: LocalActionDirectoryDefect::EscapesRepository,
        }]
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parse("local-actions: [a]\n", ConfigurationFormat::Yaml)),
        expected: [ConfigurationProblemKind::UnexpectedValueType {
            path: path(&["local-actions"]),
            expected: ExpectedValue::Mapping,
            found: "a list",
        }]
    );
}

fn minutes(minutes: f64) -> TimeoutMinutes {
    TimeoutMinutes::new(minutes).unwrap()
}

#[test]
fn job_timeout_options_read_a_minimum_and_a_maximum_in_minutes() {
    let options_of = |text: &str| {
        let parsed = parse(text, ConfigurationFormat::Yaml);
        (
            parsed
                .configuration
                .rule_settings
                .iter()
                .map(|setting| setting.options.clone())
                .collect::<Vec<_>>(),
            problems_under_their_text(&parsed, text)
                .into_iter()
                .map(|(under, kind)| (under.to_owned(), kind))
                .collect::<Vec<_>>(),
        )
    };
    let options = path(&["lint", "rules", "conventions", "job-timeout", "options"]);
    similar_asserts::assert_eq!(
        actual: options_of(
            "lint: { rules: { conventions: { job-timeout: { level: on, options: { min-minutes: 5, max-minutes: 90.5 } } } } }"
        ),
        expected: (
            vec![Some(RuleOptions::JobTimeout(
                JobTimeoutLimits::new(Some(minutes(5.0)), Some(minutes(90.5))).unwrap()
            ))],
            vec![]
        )
    );
    similar_asserts::assert_eq!(
        actual: options_of(
            "lint: { rules: { conventions: { job-timeout: { level: on, options: { max-minutes: 30 } } } } }"
        ),
        expected: (
            vec![Some(RuleOptions::JobTimeout(
                JobTimeoutLimits::new(None, Some(minutes(30.0))).unwrap()
            ))],
            vec![]
        )
    );
    similar_asserts::assert_eq!(
        actual: options_of(
            "lint: { rules: { conventions: { job-timeout: { level: on, options: { min-minutes: 0, max-minutes: soon, mystery: 1 } } } } }"
        ),
        expected: (
            vec![Some(RuleOptions::JobTimeout(JobTimeoutLimits::default()))],
            vec![
                (
                    "0".to_owned(),
                    ConfigurationProblemKind::InvalidTimeoutMinutes {
                        path: options.key("min-minutes"),
                        text: "0".to_owned(),
                    }
                ),
                (
                    "soon".to_owned(),
                    ConfigurationProblemKind::UnexpectedValueType {
                        path: options.key("max-minutes"),
                        expected: ExpectedValue::Number,
                        found: "a string",
                    }
                ),
                (
                    "mystery".to_owned(),
                    ConfigurationProblemKind::UnknownKey {
                        path: options.key("mystery")
                    }
                ),
            ]
        )
    );
    similar_asserts::assert_eq!(
        actual: options_of(
            "lint: { rules: { conventions: { job-timeout: { level: on, options: { min-minutes: 60, max-minutes: 30 } } } } }"
        ),
        expected: (
            vec![None],
            vec![(
                "60".to_owned(),
                ConfigurationProblemKind::TimeoutMinimumAboveMaximum {
                    path: options.key("min-minutes"),
                    minimum: minutes(60.0),
                    maximum: minutes(30.0),
                }
            )]
        )
    );
}

#[test]
fn excessive_macos_runner_usage_options_read_a_whole_number_limit_of_at_least_one() {
    let options_of = |limit: &str| {
        let text = format!(
            "lint: {{ rules: {{ conventions: {{ excessive-macos-runner-usage: {{ level: on, options: {{ max-macos-jobs-per-matrix: {limit} }} }} }} }} }}"
        );
        let parsed = parse(&text, ConfigurationFormat::Yaml);
        (
            parsed
                .configuration
                .rule_settings
                .iter()
                .map(|setting| setting.options.clone())
                .collect::<Vec<_>>(),
            problems_under_their_text(&parsed, &text)
                .into_iter()
                .map(|(under, kind)| (under.to_owned(), kind))
                .collect::<Vec<_>>(),
        )
    };
    let limited_to = |jobs: usize| {
        vec![Some(RuleOptions::ExcessiveMacOsRunnerUsage(
            MacOsJobsPerMatrixLimit::new(jobs).unwrap(),
        ))]
    };
    let limit_path = path(&[
        "lint",
        "rules",
        "conventions",
        "excessive-macos-runner-usage",
        "options",
        "max-macos-jobs-per-matrix",
    ]);
    similar_asserts::assert_eq!(actual: options_of("8"), expected: (limited_to(8), vec![]));
    for invalid in ["0", "2.5", "-1"] {
        similar_asserts::assert_eq!(
            actual: options_of(invalid),
            expected: (
                limited_to(5),
                vec![(
                    invalid.to_owned(),
                    ConfigurationProblemKind::InvalidPositiveWholeNumber {
                        path: limit_path.clone(),
                        text: invalid.to_owned(),
                    }
                )]
            )
        );
    }
    similar_asserts::assert_eq!(
        actual: options_of("many"),
        expected: (
            limited_to(5),
            vec![(
                "many".to_owned(),
                ConfigurationProblemKind::UnexpectedValueType {
                    path: limit_path,
                    expected: ExpectedValue::Number,
                    found: "a string",
                }
            )]
        )
    );
}

#[test]
fn missing_permissions_options_read_one_require_at_location_or_a_list() {
    let options_of = |require_at: &str| {
        let text = format!(
            "lint: {{ rules: {{ security: {{ missing-permissions: {{ level: on, options: {{ require-at: {require_at} }} }} }} }} }}"
        );
        let parsed = parse(&text, ConfigurationFormat::Yaml);
        (
            parsed
                .configuration
                .rule_settings
                .iter()
                .map(|setting| setting.options.clone())
                .collect::<Vec<_>>(),
            problems_under_their_text(&parsed, &text)
                .into_iter()
                .map(|(under, kind)| (under.to_owned(), kind))
                .collect::<Vec<_>>(),
        )
    };
    let require_at = path(&[
        "lint",
        "rules",
        "security",
        "missing-permissions",
        "options",
        "require-at",
    ]);
    let required = |requirement| vec![Some(RuleOptions::MissingPermissions(requirement))];
    similar_asserts::assert_eq!(
        actual: options_of("workflow"),
        expected: (required(PermissionRequirement::Workflow), vec![])
    );
    similar_asserts::assert_eq!(
        actual: options_of("[every-job]"),
        expected: (required(PermissionRequirement::EveryJob), vec![])
    );
    similar_asserts::assert_eq!(
        actual: options_of("[every-job, workflow, workflow]"),
        expected: (required(PermissionRequirement::WorkflowAndEveryJob), vec![])
    );
    similar_asserts::assert_eq!(
        actual: options_of("[]"),
        expected: (
            required(PermissionRequirement::WorkflowOrEveryJob),
            vec![(
                "[]".to_owned(),
                ConfigurationProblemKind::EmptyList {
                    path: require_at.clone()
                }
            )]
        )
    );
    similar_asserts::assert_eq!(
        actual: options_of("[workflow, everywhere]"),
        expected: (
            required(PermissionRequirement::Workflow),
            vec![(
                "everywhere".to_owned(),
                ConfigurationProblemKind::UnknownChoice {
                    path: require_at.index(1),
                    value: "everywhere".to_owned(),
                    choices: &["workflow", "every-job"],
                }
            )]
        )
    );
}

#[test]
fn a_runner_label_pattern_with_a_syntax_defect_is_a_problem_and_leaves_the_list() {
    let text = indoc! {r#"
        repository:
          runners: [gpu-*, "bad[", 'trailing\']
    "#};
    let parsed = parse(text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: runner_label_patterns(&parsed),
        expected: Some(vec!["gpu-*".to_owned()])
    );
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&parsed, text),
        expected: [
            (
                r#""bad[""#,
                ConfigurationProblemKind::InvalidRunnerLabelPattern {
                    path: path(&["repository", "runners"]).index(1),
                    pattern: "bad[".to_owned(),
                    problem: RunnerLabelPatternProblem::UnterminatedCharacterClass,
                }
            ),
            (
                r"'trailing\'",
                ConfigurationProblemKind::InvalidRunnerLabelPattern {
                    path: path(&["repository", "runners"]).index(2),
                    pattern: r"trailing\".to_owned(),
                    problem: RunnerLabelPatternProblem::TrailingBackslash,
                }
            ),
        ]
    );
}

#[test]
fn a_local_action_directory_needs_a_prefix_and_one_declaration() {
    let text = indoc! {r#"
        local-actions:
          ./generated: ./first
          $/generated/: ./second
          plain: ./third
          ./fourth: sources
    "#};
    let parsed = parse(text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: parsed
            .configuration
            .local_actions
            .iter()
            .map(|source| (
                source.action_directory.value.as_str(),
                source.source_directory.value.as_str()
            ))
            .collect::<Vec<_>>(),
        expected: [("generated", "first")]
    );
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&parsed, text),
        expected: [
            (
                "$/generated/",
                ConfigurationProblemKind::DuplicateLocalActionDirectory {
                    path: path(&["local-actions", "$/generated/"]),
                    directory: "generated".to_owned(),
                }
            ),
            (
                "plain",
                ConfigurationProblemKind::InvalidLocalActionDirectory {
                    path: path(&["local-actions", "plain"]),
                    directory: "plain".to_owned(),
                    defect: LocalActionDirectoryDefect::MissingPrefix,
                }
            ),
            (
                "sources",
                ConfigurationProblemKind::InvalidLocalActionDirectory {
                    path: path(&["local-actions", "./fourth"]),
                    directory: "sources".to_owned(),
                    defect: LocalActionDirectoryDefect::MissingPrefix,
                }
            ),
        ]
    );
}

#[test]
fn yaml_aliases_past_the_expansion_budget_are_one_problem_and_no_setting_is_read() {
    let inside_its_own_anchor =
        include_str!("fixtures/alias-inside-its-own-anchor-configuration.yaml");
    let parsed = parse(inside_its_own_anchor, ConfigurationFormat::Yaml);
    let past_the_budget = ConfigurationProblemKind::YamlAliasExpansionBudgetExceeded;
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&parsed, inside_its_own_anchor),
        expected: [("*ignore", past_the_budget)]
    );
    similar_asserts::assert_eq!(actual: parsed.configuration.ignores, expected: []);
}

#[test]
fn a_chain_of_forty_nested_yaml_aliases_resolves_without_a_problem() {
    let mut text = "level-0: &level-0 innermost\n".to_owned();
    for level in 1..40 {
        let below = level - 1;
        text.push_str(&format!("level-{level}: &level-{level} [*level-{below}]\n"));
    }
    let source = SourceText::new(SourceId::new(7), "actionlint.config", &text).unwrap();
    let tree = parse_configuration_tree(&source, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_yaml_tree_past_the_nesting_limit_is_a_truncated_tree_problem() {
    let text = format!("$schema: {}x{}\n", "[".repeat(300), "]".repeat(300));
    let parsed = parse(&text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(
        actual: problem_kinds(&parsed),
        expected: [
            ConfigurationProblemKind::InvalidYamlSyntax(
                YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 256 }
            ),
            ConfigurationProblemKind::TruncatedYamlTree,
        ]
    );
}

type ShellTableRow = (String, String, Vec<(ShellOptionGroup, &'static str)>);

fn shell_table(parsed: &ParsedConfigurationFile) -> Vec<ShellTableRow> {
    parsed
        .configuration
        .shells
        .iter()
        .map(|shell| {
            (
                shell.command.value.clone(),
                shell.language.value.as_str().to_owned(),
                shell
                    .shell_command_options
                    .iter()
                    .map(|option| (option.group, option.name))
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn shells_name_the_language_and_shell_options_of_a_custom_shell_command() {
    let parsed = parse(
        include_str!("fixtures/shells-with-languages-and-options.yaml"),
        ConfigurationFormat::Yaml,
    );
    similar_asserts::assert_eq!(actual: problem_kinds(&parsed), expected: []);
    similar_asserts::assert_eq!(
        actual: shell_table(&parsed),
        expected: [
            (
                "nix develop -c bash {0}".to_owned(),
                "bash".to_owned(),
                vec![
                    (ShellOptionGroup::Set, "errexit"),
                    (ShellOptionGroup::Set, "pipefail"),
                    (ShellOptionGroup::Shopt, "extglob"),
                ],
            ),
            (
                "actions-shell rust-script {0}".to_owned(),
                "rust".to_owned(),
                Vec::new(),
            ),
        ]
    );
    let custom_shells = parsed.configuration.custom_shells();
    similar_asserts::assert_eq!(
        actual: custom_shells
            .shell_for("nix  develop -c bash {0}")
            .map(|shell| shell.language().as_str()),
        expected: Some("bash")
    );
    let toml = parse(
        include_str!("fixtures/shell-with-options.toml"),
        ConfigurationFormat::Toml,
    );
    similar_asserts::assert_eq!(
        actual: shell_table(&toml),
        expected: [(
            "sh -l {0}".to_owned(),
            "sh".to_owned(),
            vec![(ShellOptionGroup::Set, "nounset")],
        )]
    );
}

#[test]
fn a_shell_entry_with_a_defect_is_a_problem_at_its_span_and_leaves_the_table() {
    let text = include_str!("fixtures/shells-with-defects.yaml");
    let parsed = parse(text, ConfigurationFormat::Yaml);
    let item = |index: usize| SettingPath::root().key("shells").index(index);
    similar_asserts::assert_eq!(
        actual: problems_under_their_text(&parsed, text),
        expected: [
            (
                "command: python3 {0}",
                ConfigurationProblemKind::MissingRequiredKey {
                    path: item(0),
                    key: "language",
                }
            ),
            (
                "language: python",
                ConfigurationProblemKind::MissingRequiredKey {
                    path: item(1),
                    key: "command",
                }
            ),
            (
                "TypeScript",
                ConfigurationProblemKind::InvalidScriptLanguage {
                    path: item(2).key("language"),
                    language: "TypeScript".to_owned(),
                    problem: InvalidScriptLanguage::UnexpectedCharacter('T'),
                }
            ),
            (
                "options",
                ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions {
                    path: item(3).key("options"),
                    language: "rust".to_owned(),
                }
            ),
            (
                "errexti",
                ConfigurationProblemKind::UnknownShellOption {
                    path: item(4).key("options").index(0),
                    language: "bash".to_owned(),
                    option: "errexti".to_owned(),
                    closest: Some("errexit".to_owned()),
                }
            ),
            (
                "bash  -l {0}",
                ConfigurationProblemKind::DuplicateShellCommand {
                    path: item(5).key("command"),
                    command: "bash -l {0}".to_owned(),
                }
            ),
            (
                "\"  \"",
                ConfigurationProblemKind::EmptyText {
                    path: item(6).key("command"),
                }
            ),
            (
                "colour",
                ConfigurationProblemKind::UnknownKey {
                    path: item(7).key("colour"),
                }
            ),
            (
                "plain text",
                ConfigurationProblemKind::UnexpectedValueType {
                    path: item(8),
                    expected: ExpectedValue::Mapping,
                    found: "a string",
                }
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: shell_table(&parsed),
        expected: [
            (
                "actions-shell rust-script {0}".to_owned(),
                "rust".to_owned(),
                Vec::new(),
            ),
            (
                "bash -l {0}".to_owned(),
                "bash".to_owned(),
                vec![(ShellOptionGroup::Set, "xtrace")],
            ),
            ("nix-shell {0}".to_owned(), "bash".to_owned(), Vec::new()),
        ]
    );
}
