use indoc::indoc;

use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::ConfigurationProblemKind;
use actionlint::configuration::DeclaredLifecyclePolicies;
use actionlint::configuration::ExpectedValue;
use actionlint::configuration::ParsedEnforcedLifecyclePolicyLayer;
use actionlint::configuration::parse_enforced_lifecycle_policy_layer;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleNotification;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleSubject;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationStart;

use super::path;
use super::slice;

fn layer(text: &str, format: ConfigurationFormat) -> ParsedEnforcedLifecyclePolicyLayer {
    let source = SourceText::new(SourceId::new(7), "policy", text).unwrap();
    parse_enforced_lifecycle_policy_layer(&source, format)
}

fn policy(id: &str, description: &str) -> LifecyclePolicy {
    LifecyclePolicy::new(
        id,
        description,
        "policy",
        vec![LifecycleSubject::Runners],
        vec![LifecycleEventKind::SupportEnds],
        vec![LifecycleNotification {
            start: NotificationStart::DaysBeforeTheEffectiveDate(90),
            severity: NotificationSeverity::Warning,
        }],
    )
}

/// The formats follow `TestEnforcedLifecycleFormats` of the Go implementation.
///
/// - [`enforced_lifecycle_test.go`, lines 120 to 142][go-formats]
///
/// [go-formats]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle_test.go#L120-L142
#[test]
fn an_enforced_policy_layer_reads_its_extends_and_policies_in_every_format() {
    let yaml = indoc! {r#"
        $schema: https://example.com/schema.json
        extends: [base.yml]
        lint:
          lifecycle:
            policies:
              - id: format
                description: format
                match: { subjects: [runners], events: [support-ends] }
                notifications: [{ starts: { before: 90d }, severity: warning }]
    "#};
    let json = r#"{"extends":["base.yml"],"lint":{"lifecycle":{"policies":[{"id":"format","description":"format","match":{"subjects":["runners"],"events":["support-ends"]},"notifications":[{"starts":{"before":"90d"},"severity":"warning"}]}]}}}"#;
    let toml = indoc! {r#"
        extends = ['base.yml']
        [[lint.lifecycle.policies]]
        id = 'format'
        description = 'format'
        match = { subjects = ['runners'], events = ['support-ends'] }
        notifications = [{ starts = { before = '90d' }, severity = 'warning' }]
    "#};
    let read = |text: &str, format| {
        let parsed = layer(text, format);
        (
            parsed.problems,
            parsed
                .layer
                .extends
                .into_iter()
                .map(|extends| extends.value)
                .collect::<Vec<_>>(),
            parsed.layer.policies,
        )
    };
    let expected = (
        Vec::new(),
        vec!["base.yml".to_owned()],
        DeclaredLifecyclePolicies::Declared(vec![policy("format", "format")]),
    );
    similar_asserts::assert_eq!(
        actual: [
            read(yaml, ConfigurationFormat::Yaml),
            read(json, ConfigurationFormat::Json),
            read(toml, ConfigurationFormat::Toml),
        ],
        expected: [expected.clone(), expected.clone(), expected]
    );
}

/// The cases follow `TestEnforcedLifecycleRejectsInvalidLayers` of the Go implementation.
///
/// - [`enforced_lifecycle_test.go`, lines 70 to 95][go-invalid]
///
/// [go-invalid]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle_test.go#L70-L95
#[test]
fn an_enforced_policy_layer_rejects_other_settings_and_a_schema_that_is_not_text() {
    let problems = |text: &str| {
        let parsed = layer(text, ConfigurationFormat::Yaml);
        parsed
            .problems
            .iter()
            .map(|problem| (slice(text, problem.span).to_owned(), problem.kind.clone()))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            problems("tools: {}"),
            problems("lint: {rules: {}}"),
            problems("$schema: 1"),
            problems("extends: base.yml"),
        ],
        expected: [
            vec![(
                "tools".to_owned(),
                ConfigurationProblemKind::UnknownKey { path: path(&["tools"]) },
            )],
            vec![(
                "rules".to_owned(),
                ConfigurationProblemKind::UnknownKey { path: path(&["lint", "rules"]) },
            )],
            vec![(
                "1".to_owned(),
                ConfigurationProblemKind::UnexpectedValueType {
                    path: path(&["$schema"]),
                    expected: ExpectedValue::Text,
                    found: "a number",
                },
            )],
            vec![(
                "base.yml".to_owned(),
                ConfigurationProblemKind::UnexpectedValueType {
                    path: path(&["extends"]),
                    expected: ExpectedValue::List,
                    found: "a string",
                },
            )],
        ]
    );
}

/// The chain follows `TestEnforcedLifecycleChains` of the Go implementation: a layer replaces an
/// inherited policy of the same id in its place and appends the others.
///
/// - [`enforced_lifecycle_test.go`, lines 19 to 64][go-chains]
///
/// [go-chains]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle_test.go#L19-L64
#[test]
fn a_layer_replaces_inherited_policies_by_id_and_a_declared_empty_list_drops_them() {
    let inherited = || vec![policy("shared", "base"), policy("base-only", "inherited")];
    let declared = |text: &str| layer(text, ConfigurationFormat::Yaml).layer.policies;
    let child = declared(indoc! {r#"
        lint:
          lifecycle:
            policies:
              - id: shared
                description: replacement
                match: { subjects: [runners], events: [support-ends] }
                notifications: [{ starts: { before: 90d }, severity: warning }]
              - id: child-only
                description: child
                match: { subjects: [runners], events: [support-ends] }
                notifications: [{ starts: { before: 90d }, severity: warning }]
    "#});
    similar_asserts::assert_eq!(
        actual: [
            child.merged_over(inherited()),
            declared("extends: [base.yml]").merged_over(inherited()),
            declared("lint: {lifecycle: {}}").merged_over(inherited()),
            declared("lint: {lifecycle: {policies: []}}").merged_over(inherited()),
            declared("lint: {lifecycle: {policies: null}}").merged_over(inherited()),
            declared("lint: {lifecycle: null}").merged_over(inherited()),
            declared("lint: null").merged_over(inherited()),
        ],
        expected: [
            vec![
                policy("shared", "replacement"),
                policy("base-only", "inherited"),
                policy("child-only", "child"),
            ],
            inherited(),
            inherited(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ]
    );
}
