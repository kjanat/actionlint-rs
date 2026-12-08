use std::time::Duration;

use actionlint_builtin_rules::{RepositoryRunnerLabels, builtin_rule_enablement, builtin_rule_set};
use actionlint_configuration::{
    CONFIGURATION_FILE_CANDIDATES, ConfigurationFormat, ConfigurationProblemKind,
    ConfigurationProblemSeverity, ExpectedValue, ForbiddenSuppressionReport,
    LocalActionDirectoryDefect, ParsedConfigurationFile, RuleLevel, RulePreset, SettingPath,
    UnsupportedSettingReason, default_configuration_file_path, duration_text,
    parse_configuration_file, parse_duration, resolve_lint_settings,
};
use actionlint_diagnostic::{RuleId, Severity};
use actionlint_source_text::{SourceId, SourceText};
use actionlint_suppression_policy::{
    ForbiddenRules, ForbiddenSuppressionReporting, RuleState, SuppressionPermission,
    SuppressionSelector,
};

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

fn path(segments: &[&str]) -> SettingPath {
    segments
        .iter()
        .fold(SettingPath::root(), |path, segment| path.key(segment))
}

fn slice(text: &str, span: actionlint_source_text::Span) -> &str {
    text.get(span.start().to_usize()..span.end().to_usize())
        .unwrap_or_default()
}

const YAML: &str = "# yaml-language-server: $schema=x\nlint:\n  rules:\n    preset: all\n    correctness:\n      deprecated-commands: warn\n      job-id: false\n      step-id: ~\n    conventions:\n      job-timeout:\n        level: error\n      forbidden-suppression:\n        level: on\n        options: { rules: [job-id], report: suppression }\n    disable: [glob]\nignores:\n  - rule: job-id\n    file: .github/workflows/*.yml\n    reason: generated\nplugins:\n  - name: example\n    component: plugins/example.wasm\nfiles:\n  includes: [\"**/*.yml\", \"!skip/**\"]\n  excludes: [\"**/testdata/**\"]\nnetwork:\n  offline: true\n  cache-directory: .cache/actionlint\n  refetch-named-references-after: 1h30m\n";

const TOML: &str = "#:schema x\n[lint.rules]\npreset = \"all\"\ndisable = [\"glob\"]\n\n[lint.rules.correctness]\ndeprecated-commands = \"warn\"\njob-id = false\n\n[lint.rules.conventions]\njob-timeout = { level = \"error\" }\nforbidden-suppression = { level = \"on\", options = { rules = [\"job-id\"], report = \"suppression\" } }\n\n[[ignores]]\nrule = \"job-id\"\nfile = \".github/workflows/*.yml\"\nreason = \"generated\"\n\n[[plugins]]\nname = \"example\"\ncomponent = \"plugins/example.wasm\"\n\n[files]\nincludes = [\"**/*.yml\", \"!skip/**\"]\nexcludes = [\"**/testdata/**\"]\n\n[network]\noffline = true\ncache-directory = \".cache/actionlint\"\nrefetch-named-references-after = \"1h30m\"\n";

const JSONC: &str = "{\n  // comment\n  \"$schema\": \"x\",\n  \"lint\": {\"rules\": {\"preset\": \"all\", \"disable\": [\"glob\"], \"correctness\": {\"deprecated-commands\": \"warn\", \"job-id\": false}, \"conventions\": {\"job-timeout\": {\"level\": \"error\"}, \"forbidden-suppression\": {\"level\": \"on\", \"options\": {\"rules\": [\"job-id\"], \"report\": \"suppression\"}}}}},\n  \"ignores\": [{\"rule\": \"job-id\", \"file\": \".github/workflows/*.yml\", \"reason\": \"generated\"}],\n  \"plugins\": [{\"name\": \"example\", \"component\": \"plugins/example.wasm\"}],\n  \"files\": {\"includes\": [\"**/*.yml\", \"!skip/**\"], \"excludes\": [\"**/testdata/**\"]},\n  \"network\": {\"offline\": true, \"cache-directory\": \".cache/actionlint\", \"refetch-named-references-after\": \"1h30m\"},\n}\n";

fn assert_full_configuration(parsed: &ParsedConfigurationFile, text: &str) {
    assert_eq!(problem_kinds(parsed), []);
    let configuration = &parsed.configuration;
    assert_eq!(
        configuration
            .rule_preset
            .as_ref()
            .map(|preset| preset.value),
        Some(RulePreset::EveryRule)
    );
    let settings: Vec<(String, RuleLevel)> = configuration
        .rule_settings
        .iter()
        .map(|setting| (setting.rule.value.clone(), setting.level.value))
        .collect();
    assert!(settings.contains(&("deprecated-commands".to_owned(), RuleLevel::Warning)));
    assert!(settings.contains(&("job-id".to_owned(), RuleLevel::Off)));
    assert!(settings.contains(&("job-timeout".to_owned(), RuleLevel::Error)));
    let forbidden = configuration
        .rule_settings
        .iter()
        .find(|setting| setting.rule.value == "forbidden-suppression")
        .and_then(|setting| setting.forbidden_suppression_options.clone())
        .unwrap();
    assert_eq!(
        forbidden.report,
        ForbiddenSuppressionReport::SuppressionWithoutFinding
    );
    assert_eq!(
        forbidden
            .rules
            .unwrap()
            .into_iter()
            .map(|rule| rule.value)
            .collect::<Vec<_>>(),
        ["job-id"]
    );
    assert_eq!(configuration.disabled_rules[0].value, "glob");
    assert_eq!(
        slice(text, configuration.disabled_rules[0].span).trim_matches('"'),
        "glob"
    );
    let ignore = &configuration.ignores[0];
    assert_eq!(ignore.rule.value, "job-id");
    assert_eq!(
        ignore.file.as_ref().unwrap().value,
        ".github/workflows/*.yml"
    );
    assert_eq!(ignore.reason.as_deref(), Some("generated"));
    assert_eq!(configuration.plugins[0].name.value, "example");
    assert_eq!(
        configuration.plugins[0].component.value,
        "plugins/example.wasm"
    );
    let selection = &configuration.file_selection;
    assert!(!selection.selects_every_file());
    assert!(selection.selects(".github/workflows/ci.yml"));
    assert!(!selection.selects("skip/ci.yml"));
    assert!(!selection.selects("a/testdata/ci.yml"));
    assert!(!selection.selects("action.yaml"));
    assert_eq!(
        configuration
            .network
            .offline
            .as_ref()
            .map(|offline| offline.value),
        Some(true)
    );
    assert_eq!(
        configuration
            .network
            .cache_directory
            .as_ref()
            .map(|directory| directory.value.as_str()),
        Some(".cache/actionlint")
    );
    assert_eq!(
        configuration
            .network
            .refetch_named_references_after
            .as_ref()
            .map(|duration| duration.value),
        Some(Duration::from_secs(5400))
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
    assert_eq!(
        CONFIGURATION_FILE_CANDIDATES.map(|(path, _)| path),
        [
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
        assert_eq!(ConfigurationFormat::of_file_name(name), format, "{name}");
    }
    for format in [
        ConfigurationFormat::Yaml,
        ConfigurationFormat::Json,
        ConfigurationFormat::JsonWithComments,
        ConfigurationFormat::Toml,
    ] {
        assert_eq!(ConfigurationFormat::parse_name(format.name()), Some(format));
        assert_eq!(format.to_string(), format.name());
        assert_eq!(
            ConfigurationFormat::of_file_name(default_configuration_file_path(format)),
            Some(format)
        );
    }
    assert_eq!(
        ConfigurationFormat::parse_name("yml"),
        Some(ConfigurationFormat::Yaml)
    );
    assert_eq!(ConfigurationFormat::parse_name("ini"), None);
}

#[test]
fn syntax_errors_are_typed_problems_with_spans() {
    let toml = parse("a = [", ConfigurationFormat::Toml);
    assert!(matches!(
        problem_kinds(&toml).as_slice(),
        [ConfigurationProblemKind::InvalidTomlSyntax { .. }]
    ));
    let json = parse("{\"a\": }", ConfigurationFormat::Json);
    assert!(matches!(
        problem_kinds(&json).as_slice(),
        [ConfigurationProblemKind::InvalidJsonSyntax { .. }]
    ));
    let yaml = parse("lint: [\n", ConfigurationFormat::Yaml);
    assert!(matches!(
        problem_kinds(&yaml).first(),
        Some(ConfigurationProblemKind::InvalidYamlSyntax(_))
    ));
    let documents = parse("lint: {}\n---\nlint: {}\n", ConfigurationFormat::Yaml);
    assert_eq!(
        problem_kinds(&documents),
        [ConfigurationProblemKind::MoreThanOneYamlDocument]
    );
    let duplicate = parse("files: {}\nfiles: {}\n", ConfigurationFormat::Yaml);
    assert_eq!(
        problem_kinds(&duplicate),
        [ConfigurationProblemKind::DuplicateKey {
            key: "files".to_owned()
        }]
    );
    let duplicate_json = parse("{\"files\": {}, \"files\": {}}", ConfigurationFormat::Json);
    assert_eq!(
        problem_kinds(&duplicate_json),
        [ConfigurationProblemKind::DuplicateKey {
            key: "files".to_owned()
        }]
    );
    let sequence_key = parse("? [a]\n: b\n", ConfigurationFormat::Yaml);
    assert_eq!(
        problem_kinds(&sequence_key),
        [ConfigurationProblemKind::KeyIsNotText { found: "a list" }]
    );
    let root = parse("[1]", ConfigurationFormat::Json);
    assert_eq!(
        problem_kinds(&root),
        [ConfigurationProblemKind::UnexpectedValueType {
            path: SettingPath::root(),
            expected: ExpectedValue::Mapping,
            found: "a list",
        }]
    );
    assert_eq!(problem_kinds(&parse("", ConfigurationFormat::Yaml)), []);
    assert_eq!(problem_kinds(&parse("null", ConfigurationFormat::Json)), []);
}

#[test]
fn yaml_aliases_resolve_to_their_anchored_nodes() {
    let parsed = parse(
        "x: &ignore\n  rule: job-id\n  job: build\nignores:\n  - *ignore\n  - *missing\n",
        ConfigurationFormat::Yaml,
    );
    assert_eq!(
        parsed.configuration.ignores[0].job.as_deref(),
        Some("build")
    );
    let kinds = problem_kinds(&parsed);
    assert!(kinds.contains(&ConfigurationProblemKind::UnknownKey { path: path(&["x"]) }));
    assert!(
        kinds.contains(&ConfigurationProblemKind::UnresolvableYamlAlias {
            name: "missing".to_owned()
        })
    );
}

#[test]
fn unknown_keys_warn_at_the_top_level_and_fail_below_it() {
    let parsed = parse(
        "mystery: 1\nlint:\n  mystery: 1\n  rules:\n    mystery: 1\n    correctness:\n      job-id: { level: on, mystery: 1 }\nfiles: { mystery: [] }\nnetwork: { mystery: 1 }\nignores: [{ rule: job-id, job: a, mystery: 1 }]\nplugins: [{ name: a, component: b, mystery: 1 }]\n",
        ConfigurationFormat::Yaml,
    );
    let unknown: Vec<(String, ConfigurationProblemSeverity)> = parsed
        .problems
        .iter()
        .map(|problem| match &problem.kind {
            ConfigurationProblemKind::UnknownKey { path } => {
                (path.to_string(), problem.kind.severity())
            }
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        unknown,
        [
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
    assert_eq!(parsed.problems[0].kind.code(), "unknown-configuration-key");
}

#[test]
fn settings_of_the_go_format_without_an_implementation_are_unsupported() {
    let parsed = parse(
        "extends: [a.yml]\nrepository: { runners: [x] }\noutput: { formats: [json] }\ntools: { shellcheck: false }\nlocal-actions: { ./a: ./b }\nself-hosted-runner: { labels: [x] }\nconfig-variables: [A]\npaths: { a: { ignore: [x] } }\noverrides: [{ includes: [a] }]\npolicy: { require-commit-hash: true }\nconfig-secrets: [A]\nassume-default-permissions: read\nlint:\n  enabled: false\n  experimental: true\n  lifecycle: { policies: {} }\n  dependencies: { fail-on-all: true }\n  message-ignores: { a: [b] }\n  rules:\n    security: warn\n    correctness:\n      preset: all\n      level: warn\n      job-id: { level: on, options: { a: 1 } }\nnetwork: { metadata-mirrors: { services: [] } }\nplugins:\n  - owner/repo@v1.0.0\n  - { name: owner/repo, version: v1.0.0 }\nconfig-variables-empty-is-unknown: 1\nrepository-empty: {}\n",
        ConfigurationFormat::Yaml,
    );
    let unsupported: Vec<(String, UnsupportedSettingReason)> = parsed
        .problems
        .iter()
        .filter_map(|problem| match &problem.kind {
            ConfigurationProblemKind::UnsupportedSetting { path, reason } => {
                assert_eq!(
                    problem.kind.severity(),
                    ConfigurationProblemSeverity::UnsupportedSetting
                );
                assert_eq!(problem.kind.code(), "unsupported-configuration-setting");
                Some((path.to_string(), *reason))
            }
            _ => None,
        })
        .collect();
    let not_implemented = UnsupportedSettingReason::NotImplemented;
    let groups = UnsupportedSettingReason::RuleGroupsNotImplemented;
    let registry = UnsupportedSettingReason::RegistryPluginsNotImplemented;
    assert_eq!(
        unsupported,
        [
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
            ("lint.lifecycle".to_owned(), not_implemented),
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
        "repository: {}\nconfig-variables: []\nplugins: []\ntools: null\n",
        ConfigurationFormat::Yaml,
    );
    assert_eq!(problem_kinds(&empty), []);
}

#[test]
fn invalid_values_name_the_setting_and_the_expected_value() {
    let parsed = parse(
        "lint:\n  rules:\n    preset: most\n    disable: glob\n    correctness:\n      job-id: loud\n      step-id: 3\n      glob: { options: {} }\n    conventions:\n      forbidden-suppression: { level: on, options: { report: some } }\n    security: []\nignores:\n  - { file: a }\n  - { rule: job-id }\n  - { rule: job-id, file: \"[\" }\n  - { rule: \"\", job: a }\n  - 3\nplugins:\n  - { component: a.wasm }\n  - { name: a }\n  - 3\nfiles: { includes: [\"[\"], excludes: 3 }\nnetwork: { offline: yes-please, refetch-named-references-after: soon, cache-directory: 3 }\n",
        ConfigurationFormat::Yaml,
    );
    let described: Vec<String> = parsed
        .problems
        .iter()
        .map(|problem| {
            assert_eq!(problem.kind.severity(), ConfigurationProblemSeverity::Error);
            assert_eq!(problem.kind.code(), "invalid-configuration-value");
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
                other => panic!("unexpected {other:?}"),
            }
        })
        .collect();
    assert_eq!(
        described,
        [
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
    assert_eq!(
        parse_duration("1d2h3m4s"),
        Some(Duration::from_secs(93_784))
    );
    assert_eq!(parse_duration("90s"), Some(Duration::from_secs(90)));
    assert_eq!(parse_duration("0s"), Some(Duration::ZERO));
    for invalid in ["", "5", "h", "1w", "1h5", "99999999999999999999d"] {
        assert_eq!(parse_duration(invalid), None, "{invalid}");
    }
    assert_eq!(duration_text(Duration::from_secs(93_784)), "1d2h3m4s");
    assert_eq!(duration_text(Duration::from_secs(86_400)), "1d");
    assert_eq!(duration_text(Duration::ZERO), "0s");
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
        assert_eq!(RuleLevel::parse(level.name()), Some(level));
    }
    for preset in [
        RulePreset::Recommended,
        RulePreset::EveryRule,
        RulePreset::NoRule,
    ] {
        assert_eq!(RulePreset::parse(preset.name()), Some(preset));
    }
    let parsed = parse(
        "lint:\n  rules:\n    correctness:\n      job-id: true\n      step-id: null\n      glob: { level: null }\n",
        ConfigurationFormat::Yaml,
    );
    let levels: Vec<RuleLevel> = parsed
        .configuration
        .rule_settings
        .iter()
        .map(|setting| setting.level.value)
        .collect();
    assert_eq!(
        levels,
        [RuleLevel::On, RuleLevel::Default, RuleLevel::Default]
    );
}

fn rule(name: &str) -> RuleId {
    RuleId::new(name).unwrap()
}

#[test]
fn lint_settings_resolve_presets_levels_disables_ignores_and_permission() {
    let declarations = builtin_rule_set().unwrap().declarations();
    let defaults = builtin_rule_enablement().unwrap();
    let parsed = parse(YAML, ConfigurationFormat::Yaml);
    let resolved = resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(7),
        &declarations,
        &defaults,
    );
    assert_eq!(resolved.problems, []);
    let state = |name: &str| resolved.enablement.state_of(&rule(name));
    assert_eq!(state("unpinned-reference"), RuleState::Enabled);
    assert_eq!(state("unused-suppression"), RuleState::Enabled);
    assert_eq!(
        state("deprecated-commands"),
        RuleState::EnabledWithSeverity(Severity::Warning)
    );
    assert_eq!(state("job-id"), RuleState::Disabled);
    assert_eq!(state("step-id"), RuleState::Enabled);
    assert_eq!(state("glob"), RuleState::Disabled);
    assert_eq!(
        state("job-timeout"),
        RuleState::EnabledWithSeverity(Severity::Error)
    );
    assert_eq!(
        resolved.permission,
        SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedRules(vec![rule("job-id")]),
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding,
        }
    );
    assert_eq!(resolved.configured_ignores.len(), 1);
    assert_eq!(
        resolved.configured_ignores[0].declared_at.source,
        SourceId::new(7)
    );
    assert_eq!(
        resolved.configured_ignores[0].selector,
        SuppressionSelector::WholeRule {
            rule: rule("job-id")
        }
    );

    let none = parse(
        "lint: { rules: { preset: none, correctness: { job-id: default } } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &none.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("step-id")),
        RuleState::Disabled
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("job-id")),
        RuleState::Disabled
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("job-timeout")),
        RuleState::Disabled
    );
    assert_eq!(
        resolved.rule_state_origins[&rule("job-id")],
        none.configuration.rule_settings[0].level.span
    );

    let missing_permissions = parse(
        "lint: { rules: { preset: none, security: { missing-permissions: default } } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &missing_permissions.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("missing-permissions")),
        RuleState::Disabled
    );

    let every_rule = parse(
        "lint: { rules: { preset: all, conventions: { job-timeout: default } } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &every_rule.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("job-timeout")),
        RuleState::Enabled
    );

    let recommended = parse(
        "lint: { rules: { preset: recommended, conventions: { forbidden-suppression: { level: warn, options: { report: violation } } }, correctness: { step-id: info } } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &recommended.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("job-timeout")),
        RuleState::Disabled
    );
    assert_eq!(
        resolved.enablement.state_of(&rule("step-id")),
        RuleState::EnabledWithSeverity(Severity::Information)
    );
    assert_eq!(
        resolved.permission,
        SuppressionPermission::Forbidden {
            rules: ForbiddenRules::EveryRule,
            reporting: ForbiddenSuppressionReporting::KeepFindingWithoutReport,
        }
    );
    let all_reported = parse(
        "lint: { rules: { conventions: { forbidden-suppression: on } } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &all_reported.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    assert_eq!(
        resolved.permission,
        SuppressionPermission::Forbidden {
            rules: ForbiddenRules::EveryRule,
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding,
        }
    );
    let off = parse(
        "lint: { rules: { conventions: { forbidden-suppression: off } } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &off.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    assert_eq!(resolved.permission, SuppressionPermission::Allowed);
    assert_eq!(
        resolved.enablement.state_of(&rule("forbidden-suppression")),
        RuleState::Disabled
    );
}

#[test]
fn unknown_rules_and_codes_warn_and_suggest_the_closest_rule() {
    let declarations = builtin_rule_set().unwrap().declarations();
    let defaults = builtin_rule_enablement().unwrap();
    let parsed = parse(
        "lint:\n  rules:\n    correctness:\n      job-ids: off\n      excessive-macos-runner-usage: off\n    conventions:\n      forbidden-suppression: { level: on, options: { rules: [stepid] } }\n    disable: [globb]\nignores:\n  - { rule: job-id/no-such-code, job: a }\n  - { rule: coercion, job: a }\n  - { rule: job-id/invalid-job-id, job: a }\n  - { rule: nope/code, job: a }\n  - { rule: id, job: a }\n",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(1),
        &declarations,
        &defaults,
    );
    let described: Vec<String> = resolved
        .problems
        .iter()
        .map(|problem| {
            assert_eq!(
                problem.kind.severity(),
                ConfigurationProblemSeverity::Warning
            );
            assert_eq!(problem.kind.code(), "unknown-configured-rule");
            match &problem.kind {
                ConfigurationProblemKind::UnknownRule {
                    path,
                    name,
                    closest,
                } => format!("{path} {name} {closest:?}"),
                ConfigurationProblemKind::UnknownRuleCode { path, rule, code } => {
                    format!("{path} {rule}/{code}")
                }
                other => panic!("unexpected {other:?}"),
            }
        })
        .collect();
    assert_eq!(
        described,
        [
            "lint.rules.correctness.job-ids job-ids Some(\"job-id\")",
            "lint.rules.correctness.excessive-macos-runner-usage excessive-macos-runner-usage None",
            "lint.rules.conventions.forbidden-suppression.options.rules[0] stepid Some(\"step-id\")",
            "lint.rules.disable[0] globb Some(\"glob\")",
            "ignores[0].rule job-id/no-such-code",
            "ignores[1].rule coercion None",
            "ignores[3].rule nope None",
        ]
    );
    assert_eq!(resolved.configured_ignores.len(), 2);
    assert!(matches!(
        resolved.configured_ignores[0].selector,
        SuppressionSelector::OneCode { .. }
    ));
    assert_eq!(resolved.configured_ignores[1].selector.text(), "id");
    assert!(matches!(
        resolved.configured_ignores[1].selector,
        SuppressionSelector::GoRule { .. }
    ));
}

#[test]
fn toml_date_times_and_floats_have_their_own_kinds() {
    let parsed = parse(
        "files = 1979-05-27\nnetwork = 1.5\n",
        ConfigurationFormat::Toml,
    );
    assert_eq!(
        problem_kinds(&parsed),
        [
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
    assert_eq!(
        problem_kinds(&booleans),
        [ConfigurationProblemKind::UnexpectedValueType {
            path: path(&["files"]),
            expected: ExpectedValue::Mapping,
            found: "a boolean",
        }]
    );
    assert_eq!(SettingPath::root().index(2).key("a").to_string(), "[2].a");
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

// The legacy key moves to repository.runners at upstream/actionlint internal/input/configuration/repository_migration.go:85.
#[test]
fn legacy_self_hosted_runner_labels_join_repository_runners() {
    let both = parse(
        "self-hosted-runner:\n  labels: [legacy-*]\n  mystery: 1\nrepository:\n  runners: [modern]\n",
        ConfigurationFormat::Yaml,
    );
    assert_eq!(
        runner_label_patterns(&both),
        Some(vec!["modern".to_owned(), "legacy-*".to_owned()])
    );
    assert_eq!(
        problem_kinds(&both),
        [ConfigurationProblemKind::UnknownKey {
            path: path(&["self-hosted-runner", "mystery"])
        }]
    );
    assert_eq!(
        both.problems[0].kind.severity(),
        ConfigurationProblemSeverity::Warning
    );
    let legacy_only = parse(
        "self-hosted-runner: {labels: []}\n",
        ConfigurationFormat::Yaml,
    );
    assert_eq!(runner_label_patterns(&legacy_only), Some(Vec::new()));
    for undeclared in [
        "self-hosted-runner: null\n",
        "self-hosted-runner: {}\n",
        "{}\n",
    ] {
        assert_eq!(
            runner_label_patterns(&parse(undeclared, ConfigurationFormat::Yaml)),
            None,
            "{undeclared}"
        );
    }
    let nested_unknown = parse("repository: {mystery: 1}\n", ConfigurationFormat::Yaml);
    assert_eq!(
        nested_unknown.problems[0].kind.severity(),
        ConfigurationProblemSeverity::Error
    );
}

#[test]
fn local_actions_normalize_both_directories() {
    let parsed = parse(
        "local-actions:\n  ./generated/: $/actions/./source\n  $/root: ./\n",
        ConfigurationFormat::Yaml,
    );
    assert_eq!(problem_kinds(&parsed), []);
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
    assert_eq!(
        sources,
        [
            ("generated".to_owned(), "actions/source".to_owned()),
            ("root".to_owned(), String::new()),
        ]
    );
    assert_eq!(
        problem_kinds(&parse(
            "local-actions:\n  ./a\\b: ./c\n",
            ConfigurationFormat::Yaml
        )),
        [ConfigurationProblemKind::InvalidLocalActionDirectory {
            path: path(&["local-actions", "./a\\b"]),
            directory: "./a\\b".to_owned(),
            defect: LocalActionDirectoryDefect::NotLiteral,
        }]
    );
    assert_eq!(
        problem_kinds(&parse(
            "local-actions:\n  .//a: ./c\n",
            ConfigurationFormat::Yaml
        )),
        [ConfigurationProblemKind::InvalidLocalActionDirectory {
            path: path(&["local-actions", ".//a"]),
            directory: ".//a".to_owned(),
            defect: LocalActionDirectoryDefect::EscapesRepository,
        }]
    );
    assert_eq!(
        problem_kinds(&parse("local-actions: [a]\n", ConfigurationFormat::Yaml)),
        [ConfigurationProblemKind::UnexpectedValueType {
            path: path(&["local-actions"]),
            expected: ExpectedValue::Mapping,
            found: "a list",
        }]
    );
}
