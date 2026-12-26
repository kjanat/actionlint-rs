use indoc::indoc;

use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::ConfigurationProblemKind;
use actionlint::configuration::ResolvedLintSettings;
use actionlint::configuration::resolve_lint_settings;
use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::RuleNamespace;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_declarations::DeclaredCode;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::rule_selectors::RuleCheck;
use actionlint_rule_analysis::rule_selectors::SuppressionSelector;
use actionlint_rule_analysis::suppression::ForbiddenRules;
use actionlint_rule_analysis::suppression::ForbiddenSuppressionReporting;
use actionlint_rule_analysis::suppression::SuppressionPermission;
use actionlint_source_text::SourceId;

use super::declared_rule;
use super::parse;
use super::path;
use super::problem_kinds;
use super::rule;

fn rules_that_go_rule_ids_name() -> Vec<RuleDeclaration> {
    vec![
        declared_rule("events", &["schedule-without-entries"]),
        declared_rule("cron-schedule", &["invalid-cron-expression"]),
        declared_rule("workflow-call-interface", &["default-of-required-input"]),
        declared_rule("workflow-dispatch-input", &["choice-without-options"]),
        declared_rule(
            "syntax-check",
            &[
                "unknown-event",
                "missing-required-key",
                "missing-one-of-keys",
                "wrong-value-shape",
            ],
        ),
        declared_rule("empty-defaults", &["defaults-without-setting"]),
        declared_rule("job-id", &["invalid-job-id"]),
        declared_rule("step-id", &["invalid-step-id"]),
    ]
}

fn resolved(text: &str) -> ResolvedLintSettings {
    let parsed = parse(text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(actual: problem_kinds(&parsed), expected: [], "{text}");
    resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(1),
        &rules_that_go_rule_ids_name(),
        GO_RULE_NAMES,
        &RuleEnablement::every_rule_enabled(),
    )
}

fn code(name: &str) -> DiagnosticCode {
    DiagnosticCode::new(name).unwrap()
}

fn whole_rule(name: &str) -> RuleCheck {
    RuleCheck::WholeRule { rule: rule(name) }
}

fn one_code(rule_name: &str, code_name: &str) -> RuleCheck {
    RuleCheck::OneCode {
        rule: rule(rule_name),
        code: code(code_name),
    }
}

fn states(resolved: &ResolvedLintSettings, checks: &[RuleCheck]) -> Vec<(String, RuleState)> {
    checks
        .iter()
        .map(|check| match check {
            RuleCheck::WholeRule { rule } => (rule.to_string(), resolved.enablement.state_of(rule)),
            RuleCheck::OneCode { rule, code } => (
                format!("{rule}/{code}"),
                resolved.enablement.state_of_code(rule, code),
            ),
        })
        .collect()
}

fn checks_of_events() -> Vec<RuleCheck> {
    vec![
        whole_rule("events"),
        whole_rule("cron-schedule"),
        whole_rule("workflow-call-interface"),
        whole_rule("workflow-dispatch-input"),
        one_code("syntax-check", "unknown-event"),
    ]
}

#[test]
fn a_go_rule_id_in_a_rule_level_sets_every_rule_and_code_it_covers() {
    let resolved = resolved(indoc! {r#"
        lint:
          rules:
            correctness:
              events: warn
              id: off
    "#});
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    let warning = RuleState::EnabledWithSeverity(Severity::Warning);
    similar_asserts::assert_eq!(
        actual: states(
            &resolved,
            &[
                checks_of_events(),
                vec![
                    whole_rule("job-id"),
                    whole_rule("step-id"),
                    one_code("syntax-check", "missing-required-key"),
                ],
            ]
            .concat()
        ),
        expected: [
            ("events".to_owned(), warning),
            ("cron-schedule".to_owned(), warning),
            ("workflow-call-interface".to_owned(), warning),
            ("workflow-dispatch-input".to_owned(), warning),
            ("syntax-check/unknown-event".to_owned(), warning),
            ("job-id".to_owned(), RuleState::Disabled),
            ("step-id".to_owned(), RuleState::Disabled),
            ("syntax-check/missing-required-key".to_owned(), RuleState::Enabled),
        ]
    );
}

#[test]
fn a_go_rule_id_in_the_disable_list_disables_every_rule_and_code_it_covers() {
    let resolved = resolved("lint: { rules: { disable: [events] } }");
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    similar_asserts::assert_eq!(
        actual: states(&resolved, &checks_of_events()),
        expected: [
            ("events".to_owned(), RuleState::Disabled),
            ("cron-schedule".to_owned(), RuleState::Disabled),
            ("workflow-call-interface".to_owned(), RuleState::Disabled),
            ("workflow-dispatch-input".to_owned(), RuleState::Disabled),
            ("syntax-check/unknown-event".to_owned(), RuleState::Disabled),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved.enablement.state_of(&rule("syntax-check")),
        expected: RuleState::Enabled
    );
}

#[test]
fn a_go_rule_id_in_the_forbidden_rules_forbids_every_rule_and_code_it_covers() {
    let resolved = resolved(indoc! {r#"
        lint:
          rules:
            conventions:
              forbidden-suppression: { level: on, options: { rules: [events] } }
    "#});
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    similar_asserts::assert_eq!(
        actual: resolved.permission,
        expected: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(checks_of_events()),
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding,
        }
    );
}

#[test]
fn a_go_rule_and_code_resolves_through_the_go_code_table_in_levels_and_ignores() {
    let resolved = resolved(indoc! {r#"
        lint:
          rules:
            correctness:
              syntax-check/missing-key: error
        ignores:
          - { rule: syntax-check/missing-key, job: a }
    "#});
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    let missing_key = vec![
        one_code("empty-defaults", "defaults-without-setting"),
        one_code("syntax-check", "missing-one-of-keys"),
        one_code("syntax-check", "missing-required-key"),
    ];
    let error = RuleState::EnabledWithSeverity(Severity::Error);
    similar_asserts::assert_eq!(
        actual: states(&resolved, &missing_key),
        expected: [
            ("empty-defaults/defaults-without-setting".to_owned(), error),
            ("syntax-check/missing-one-of-keys".to_owned(), error),
            ("syntax-check/missing-required-key".to_owned(), error),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolved
            .configured_ignores
            .iter()
            .map(|ignore| (ignore.selector.text(), ignore.selector.clone()))
            .collect::<Vec<_>>(),
        expected: [(
            "syntax-check/missing-key".to_owned(),
            SuppressionSelector::GoCode {
                go_rule: "syntax-check".to_owned(),
                go_code: "missing-key".to_owned(),
                checks: missing_key,
            }
        )]
    );
}

#[test]
fn the_go_rule_id_unused_suppression_also_sets_inline_suppression() {
    let resolved = resolved("lint: { rules: { conventions: { unused-suppression: off } } }");
    similar_asserts::assert_eq!(actual: resolved.problems, expected: []);
    similar_asserts::assert_eq!(
        actual: states(
            &resolved,
            &[whole_rule("unused-suppression"), whole_rule("inline-suppression")]
        ),
        expected: [
            ("unused-suppression".to_owned(), RuleState::Disabled),
            ("inline-suppression".to_owned(), RuleState::Disabled),
        ]
    );
}

#[test]
fn a_go_rule_id_with_a_code_it_lacks_is_an_unknown_code_of_that_go_rule() {
    let parsed = parse(
        "lint: { rules: { disable: [id/no-such-code] } }",
        ConfigurationFormat::Yaml,
    );
    let resolved = resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(1),
        &rules_that_go_rule_ids_name(),
        GO_RULE_NAMES,
        &RuleEnablement::every_rule_enabled(),
    );
    similar_asserts::assert_eq!(
        actual: problem_kinds_of(&resolved),
        expected: [ConfigurationProblemKind::UnknownRuleCode {
            path: path(&["lint", "rules", "disable"]).index(0),
            rule: "id".to_owned(),
            code: "no-such-code".to_owned(),
        }]
    );
}

#[test]
fn the_go_errexit_status_rule_sets_the_errexit_status_rule_of_the_rshellcheck_plugin() {
    let parsed = parse(
        indoc! {r#"
            lint:
              rules:
                suspicious:
                  errexit-status: warn
        "#},
        ConfigurationFormat::Yaml,
    );
    let errexit_status = RuleId::in_namespace(
        &RuleNamespace::new("rshellcheck").unwrap(),
        &rule("errexit-status"),
    );
    let declaration = RuleDeclaration::new(
        errexit_status.clone(),
        "a plugin rule of this test",
        "RunScript",
        vec![DeclaredCode::new(
            code("status-read-after-errexit-command"),
            Severity::Warning,
        )],
        Vec::new(),
    )
    .unwrap();
    let resolved = resolve_lint_settings(
        &parsed.configuration,
        SourceId::new(1),
        &[declaration],
        GO_RULE_NAMES,
        &RuleEnablement::every_rule_enabled()
            .with_state(errexit_status.clone(), RuleState::Disabled),
    );
    similar_asserts::assert_eq!(
        actual: (
            problem_kinds_of(&resolved),
            resolved.enablement.state_of(&errexit_status),
        ),
        expected: (Vec::new(), RuleState::EnabledWithSeverity(Severity::Warning)),
    );
}

fn problem_kinds_of(resolved: &ResolvedLintSettings) -> Vec<ConfigurationProblemKind> {
    resolved
        .problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect()
}
