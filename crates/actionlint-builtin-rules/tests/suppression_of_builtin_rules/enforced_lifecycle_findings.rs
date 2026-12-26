use indoc::indoc;

use actionlint_builtin_rules::BuiltinRuleInputs;
use actionlint_builtin_rules::builtin_rule_set_with_inputs;
use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleNotification;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleSubject;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationStart;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::suppression::IgnoreLocation;
use actionlint_rule_analysis::suppression::PolicyOutcome;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::apply_policy;
use actionlint_workflow_documents::model::DocumentKind;

use super::ignore;
use super::whole;

const SUPPORTED_NODE_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/setup-node@v4
            with:
              node-version: 24
"#};

const SUPPORTED_NODE_WORKFLOW_WITH_AN_IGNORE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/setup-node@v4
            with:
              node-version: 24 # actionlint:ignore runtime-lifecycle
"#};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecidingPolicy {
    ProjectPolicy,
    EnforcedPolicy,
}

fn notice() -> Vec<LifecyclePolicy> {
    vec![LifecyclePolicy::new(
        "notice",
        "Notify before support ends.",
        "policy.yml",
        vec![LifecycleSubject::LanguageRuntimes],
        vec![LifecycleEventKind::SupportEnds],
        vec![LifecycleNotification {
            start: NotificationStart::DaysBeforeTheEffectiveDate(600),
            severity: NotificationSeverity::Warning,
        }],
    )]
}

fn workflow_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.record_assessment_date(CalendarDate::parse("2026-12-08").unwrap());
    builder.build()
}

fn outcome_of(
    workflow: &str,
    deciding_policy: DecidingPolicy,
    policy: &SuppressionPolicy,
) -> PolicyOutcome {
    let project = workflow_project(workflow);
    let inputs = match deciding_policy {
        DecidingPolicy::ProjectPolicy => BuiltinRuleInputs {
            lifecycle_policies: notice(),
            ..BuiltinRuleInputs::default()
        },
        DecidingPolicy::EnforcedPolicy => BuiltinRuleInputs {
            enforced_lifecycle_policies: notice(),
            ..BuiltinRuleInputs::default()
        },
    };
    let rules = builtin_rule_set_with_inputs(inputs).unwrap();
    let analysis = analyze(&project, &rules);
    apply_policy(
        &project,
        &rules.declarations(),
        GO_RULE_NAMES,
        analysis.diagnostics,
        &analysis.completeness,
        policy,
    )
    .unwrap()
}

fn reported_and_suppressed(outcome: &PolicyOutcome) -> (Vec<(String, Severity)>, usize) {
    (
        outcome
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                ["runtime-lifecycle", "unused-suppression"].contains(&diagnostic.rule().as_str())
            })
            .map(|diagnostic| {
                (
                    format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                    diagnostic.severity(),
                )
            })
            .collect(),
        outcome
            .suppressed
            .iter()
            .filter(|suppressed| suppressed.diagnostic.rule().as_str() == "runtime-lifecycle")
            .count(),
    )
}

fn runtime_lifecycle_in_state(state: RuleState) -> SuppressionPolicy {
    SuppressionPolicy {
        enablement: RuleEnablement::default()
            .with_state(RuleId::new("runtime-lifecycle").unwrap(), state),
        ..SuppressionPolicy::default()
    }
}

fn reported(code: &str, severity: Severity) -> (String, Severity) {
    (code.to_owned(), severity)
}

#[test]
fn an_inline_directive_suppresses_a_project_policy_finding_and_leaves_an_enforced_one() {
    let policy = SuppressionPolicy::default();
    similar_asserts::assert_eq!(
        actual: [
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW_WITH_AN_IGNORE,
                DecidingPolicy::ProjectPolicy,
                &policy
            )),
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW_WITH_AN_IGNORE,
                DecidingPolicy::EnforcedPolicy,
                &policy
            )),
        ],
        expected: [
            (Vec::new(), 1),
            (
                vec![
                    reported("runtime-lifecycle/support-ends", Severity::Warning),
                    reported(
                        "unused-suppression/unused-suppression-selector",
                        Severity::Information
                    ),
                ],
                0
            ),
        ]
    );
}

#[test]
fn a_configured_ignore_suppresses_a_project_policy_finding_and_leaves_an_enforced_one() {
    let policy = SuppressionPolicy {
        configured_ignores: vec![ignore(
            whole("runtime-lifecycle"),
            IgnoreLocation::new(Some(".github/workflows/ci.yml"), None, None, None).unwrap(),
        )],
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: [
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW,
                DecidingPolicy::ProjectPolicy,
                &policy
            )),
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW,
                DecidingPolicy::EnforcedPolicy,
                &policy
            )),
        ],
        expected: [
            (Vec::new(), 1),
            (
                vec![
                    reported(
                        "unused-suppression/unused-configured-ignore",
                        Severity::Information
                    ),
                    reported("runtime-lifecycle/support-ends", Severity::Warning),
                ],
                0
            ),
        ]
    );
}

#[test]
fn a_disabled_rule_drops_a_project_policy_finding_and_keeps_an_enforced_one() {
    let policy = runtime_lifecycle_in_state(RuleState::Disabled);
    similar_asserts::assert_eq!(
        actual: [
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW,
                DecidingPolicy::ProjectPolicy,
                &policy
            )),
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW,
                DecidingPolicy::EnforcedPolicy,
                &policy
            )),
        ],
        expected: [
            (Vec::new(), 0),
            (
                vec![reported("runtime-lifecycle/support-ends", Severity::Warning)],
                0
            ),
        ]
    );
}

#[test]
fn a_configured_level_leaves_the_severity_that_a_lifecycle_policy_decided() {
    let policy = runtime_lifecycle_in_state(RuleState::EnabledWithSeverity(Severity::Error));
    similar_asserts::assert_eq!(
        actual: [
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW,
                DecidingPolicy::ProjectPolicy,
                &policy
            )),
            reported_and_suppressed(&outcome_of(
                SUPPORTED_NODE_WORKFLOW,
                DecidingPolicy::EnforcedPolicy,
                &policy
            )),
        ],
        expected: [
            (
                vec![reported("runtime-lifecycle/support-ends", Severity::Warning)],
                0
            ),
            (
                vec![reported("runtime-lifecycle/support-ends", Severity::Warning)],
                0
            ),
        ]
    );
}
