use actionlint_builtin_rules::{BuiltinRuleInputs, builtin_rule_set_with_inputs};
use actionlint_diagnostic::{
    LifecyclePolicyEnforcement, LifecyclePolicyReport, LifecycleReport, Severity,
};
use actionlint_project_model::runner_inventory_and_support_lifecycle::{
    LifecycleEventKind, LifecycleNotification, LifecyclePolicy, LifecycleRuleLevel,
    LifecycleSubject, NotificationSeverity, NotificationStart,
};
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::indoc;

use crate::common::ProjectFixture;

const SCHEDULE: &str = "https://raw.githubusercontent.com/nodejs/Release/6065a837c0c151577f449c666fec019069ffba77/schedule.json";

#[derive(Debug, Clone, PartialEq, Eq)]
struct RuntimeFinding {
    code: String,
    text: String,
    statement: String,
    help: Option<String>,
}

fn findings_on(
    workflow: &str,
    date: Option<&str>,
    inputs: BuiltinRuleInputs,
) -> Vec<RuntimeFinding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", workflow);
    if let Some(date) = date {
        fixture.assessment_date(date);
    }
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set_with_inputs(inputs).unwrap());
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "runtime-lifecycle")
        .map(|diagnostic| RuntimeFinding {
            code: diagnostic.code().to_string(),
            text: project
                .source(diagnostic.origin().source)
                .unwrap()
                .slice(diagnostic.origin().span)
                .unwrap()
                .to_owned(),
            statement: diagnostic.message().to_owned(),
            help: diagnostic.help().map(str::to_owned),
        })
        .collect()
}

fn findings(workflow: &str) -> Vec<RuntimeFinding> {
    findings_on(workflow, Some("2026-12-08"), BuiltinRuleInputs::default())
}

fn finding(code: &str, text: &str, statement: &str, help: &str) -> RuntimeFinding {
    RuntimeFinding {
        code: code.to_owned(),
        text: text.to_owned(),
        statement: statement.to_owned(),
        help: Some(format!("{help}, see {SCHEDULE}")),
    }
}

const SUPPORT_ENDED: &str =
    include_str!("../../../../tests/fixtures/go-codes/runtime-lifecycle/support-ended.yml");
const SUPPORT_ENDS: &str =
    include_str!("../../../../tests/fixtures/go-codes/runtime-lifecycle/support-ends.yml");
const SUPPORT_STARTS: &str =
    include_str!("../../../../tests/fixtures/go-codes/runtime-lifecycle/support-starts.yml");

#[test]
fn a_node_version_past_its_end_or_not_yet_released_is_reported_at_the_value() {
    similar_asserts::assert_eq!(
        actual: [findings(SUPPORT_ENDED), findings(SUPPORT_STARTS)],
        expected: [
            vec![finding(
                "support-ends",
                "16",
                "support for Node.js 16 ended on 2023-09-11",
                "select a supported Node.js release",
            )],
            vec![finding(
                "support-starts",
                "27",
                "Node.js 27 is scheduled for release on 2027-04-22 and is not yet available",
                "select a released Node.js version",
            )],
        ]
    );
}

#[test]
fn a_supported_node_version_is_reported_once_a_lifecycle_policy_notifies_before_its_end() {
    let notify_before = |days: u32| BuiltinRuleInputs {
        lifecycle_policies: vec![LifecyclePolicy::new(
            "notify-early",
            "Notify before support ends.",
            "actionlint.yaml",
            vec![LifecycleSubject::LanguageRuntimes],
            vec![LifecycleEventKind::SupportEnds],
            vec![LifecycleNotification {
                start: NotificationStart::DaysBeforeTheEffectiveDate(days),
                severity: NotificationSeverity::Warning,
            }],
        )],
        ..BuiltinRuleInputs::default()
    };
    similar_asserts::assert_eq!(
        actual: [
            findings(SUPPORT_ENDS),
            findings_on(SUPPORT_ENDS, Some("2026-12-08"), notify_before(600)),
            findings_on(SUPPORT_ENDS, Some("2026-12-08"), notify_before(30)),
        ],
        expected: [
            Vec::new(),
            vec![finding(
                "support-ends",
                "24",
                "support for Node.js 24 ends on 2028-04-30",
                "plan a move to a newer Node.js release",
            )],
            Vec::new(),
        ]
    );
}

#[test]
fn an_enforced_lifecycle_policy_reports_a_supported_node_version_before_its_end() {
    let policy = |days: u32| {
        LifecyclePolicy::new(
            "enforced-notice",
            "Require a notice before support ends.",
            "required-policy.yml",
            vec![LifecycleSubject::LanguageRuntimes],
            vec![LifecycleEventKind::SupportEnds],
            vec![LifecycleNotification {
                start: NotificationStart::DaysBeforeTheEffectiveDate(days),
                severity: NotificationSeverity::Error,
            }],
        )
    };
    let enforcing_before = |days: u32| BuiltinRuleInputs {
        enforced_lifecycle_policies: vec![policy(days)],
        ..BuiltinRuleInputs::default()
    };
    similar_asserts::assert_eq!(
        actual: [
            findings_on(SUPPORT_ENDS, Some("2026-12-08"), enforcing_before(600)),
            findings_on(SUPPORT_ENDS, Some("2026-12-08"), enforcing_before(30)),
        ],
        expected: [
            vec![finding(
                "support-ends",
                "24",
                "support for Node.js 24 ends on 2028-04-30",
                "plan a move to a newer Node.js release",
            )],
            Vec::new(),
        ]
    );
}

#[test]
fn a_finding_that_a_started_notification_decides_carries_its_lifecycle_report() {
    let policy = |id: &str, origin: &str, severity| {
        LifecyclePolicy::new(
            id,
            "Notify before support ends.",
            origin,
            vec![LifecycleSubject::LanguageRuntimes],
            vec![LifecycleEventKind::SupportEnds],
            vec![LifecycleNotification {
                start: NotificationStart::DaysBeforeTheEffectiveDate(600),
                severity,
            }],
        )
    };
    let inputs = BuiltinRuleInputs {
        lifecycle_policies: vec![policy(
            "project-notice",
            "actionlint.yaml",
            NotificationSeverity::Warning,
        )],
        enforced_lifecycle_policies: vec![policy(
            "required-notice",
            "https://example.com/policy.yml",
            NotificationSeverity::Error,
        )],
        ..BuiltinRuleInputs::default()
    };
    let lifecycle_reports = |workflow: &str, inputs: BuiltinRuleInputs| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", workflow);
        fixture.assessment_date("2026-12-08");
        let project = fixture.build();
        analyze(&project, &builtin_rule_set_with_inputs(inputs).unwrap())
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule().as_str() == "runtime-lifecycle")
            .map(|diagnostic| diagnostic.lifecycle().cloned())
            .collect::<Vec<_>>()
    };
    let started = |id: &str, origin: &str, severity, enforcement| LifecyclePolicyReport {
        id: id.to_owned(),
        description: "Notify before support ends.".to_owned(),
        origin: origin.to_owned(),
        severity,
        starts_on: "2026-09-08".to_owned(),
        enforcement,
    };
    similar_asserts::assert_eq!(
        actual: [
            lifecycle_reports(SUPPORT_ENDS, inputs),
            lifecycle_reports(SUPPORT_ENDED, BuiltinRuleInputs::default()),
        ],
        expected: [
            vec![Some(LifecycleReport {
                subject: "language-runtimes".to_owned(),
                name: "node24".to_owned(),
                event: "support-ends".to_owned(),
                source: SCHEDULE.to_owned(),
                announced_on: None,
                effective_on: Some("2028-04-30".to_owned()),
                as_of: "2026-12-08".to_owned(),
                policies: vec![
                    started(
                        "project-notice",
                        "actionlint.yaml",
                        Severity::Warning,
                        LifecyclePolicyEnforcement::Optional,
                    ),
                    started(
                        "required-notice",
                        "https://example.com/policy.yml",
                        Severity::Error,
                        LifecyclePolicyEnforcement::Required,
                    ),
                ],
            })],
            vec![None],
        ]
    );
}

#[test]
fn an_enforced_policy_decides_a_finding_in_an_action_that_one_job_or_two_jobs_call() {
    let setup_action = indoc! {r#"
        name: Setup
        description: Set up Node.js
        runs:
          using: composite
          steps:
            - uses: actions/setup-node@v4
              with:
                node-version: 16
    "#};
    let called_from_one_job = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/setup
    "#};
    let called_from_two_jobs = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/setup
          windows:
            runs-on: windows-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/setup
    "#};
    let deciding_policies = |workflow: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", workflow);
        let setup = fixture.manifest("actions/setup/action.yml", setup_action);
        fixture.resolve_all_to_manifest("./actions/setup", setup, "actions/setup");
        fixture.assessment_date("2026-12-08");
        let inputs = BuiltinRuleInputs {
            enforced_lifecycle_policies: vec![LifecyclePolicy::new(
                "organisation-node-policy",
                "Node.js releases past their end fail the check.",
                "enforced-policy.yaml",
                vec![LifecycleSubject::LanguageRuntimes],
                vec![LifecycleEventKind::SupportEnds],
                vec![LifecycleNotification {
                    start: NotificationStart::OnTheEffectiveDate,
                    severity: NotificationSeverity::Error,
                }],
            )],
            ..BuiltinRuleInputs::default()
        };
        analyze(
            &fixture.build(),
            &builtin_rule_set_with_inputs(inputs).unwrap(),
        )
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "runtime-lifecycle")
        .map(|diagnostic| {
            let lifecycle = diagnostic.lifecycle().into_iter();
            (
                lifecycle
                    .flat_map(|lifecycle| &lifecycle.policies)
                    .map(|policy| policy.id.clone())
                    .collect::<Vec<_>>(),
                diagnostic.is_decided_by_an_enforced_policy(),
            )
        })
        .collect::<Vec<_>>()
    };
    let decided_by_the_enforced_policy = vec![(vec!["organisation-node-policy".to_owned()], true)];
    similar_asserts::assert_eq!(
        actual: [
            deciding_policies(called_from_one_job),
            deciding_policies(called_from_two_jobs),
        ],
        expected: [
            decided_by_the_enforced_policy.clone(),
            decided_by_the_enforced_policy,
        ]
    );
}

#[test]
fn the_configured_level_fixes_the_severity_of_a_policy_finding_and_an_enforced_policy_raises_it() {
    let notice = |severity| {
        vec![LifecyclePolicy::new(
            "notice",
            "Notify before support ends.",
            "actionlint.yaml",
            vec![LifecycleSubject::LanguageRuntimes],
            vec![LifecycleEventKind::SupportEnds],
            vec![LifecycleNotification {
                start: NotificationStart::DaysBeforeTheEffectiveDate(600),
                severity,
            }],
        )]
    };
    let severities = |level, project, enforced| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", SUPPORT_ENDS);
        fixture.assessment_date("2026-12-08");
        let project_with_workflow = fixture.build();
        let inputs = BuiltinRuleInputs {
            lifecycle_policies: project,
            enforced_lifecycle_policies: enforced,
            runtime_lifecycle_level: level,
            ..BuiltinRuleInputs::default()
        };
        analyze(
            &project_with_workflow,
            &builtin_rule_set_with_inputs(inputs).unwrap(),
        )
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "runtime-lifecycle")
        .map(|diagnostic| diagnostic.severity())
        .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            severities(
                LifecycleRuleLevel::Default,
                notice(NotificationSeverity::Information),
                Vec::new()
            ),
            severities(
                LifecycleRuleLevel::Fixed(NotificationSeverity::Error),
                notice(NotificationSeverity::Information),
                Vec::new()
            ),
            severities(
                LifecycleRuleLevel::Off,
                notice(NotificationSeverity::Information),
                Vec::new()
            ),
            severities(
                LifecycleRuleLevel::Fixed(NotificationSeverity::Information),
                notice(NotificationSeverity::Information),
                notice(NotificationSeverity::Error)
            ),
            severities(
                LifecycleRuleLevel::Off,
                Vec::new(),
                notice(NotificationSeverity::Warning)
            ),
        ],
        expected: [
            vec![Severity::Information],
            vec![Severity::Error],
            Vec::new(),
            vec![Severity::Error],
            vec![Severity::Warning],
        ]
    );
}

#[test]
fn only_a_literal_node_version_of_actions_setup_node_on_an_assessment_date_is_checked() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: Actions/Setup-Node@v4
                with:
                  NODE-VERSION: ' v16.x '
              - uses: actions/setup-node/sub@v4
                with:
                  node-version: 16
              - uses: someone/setup-node@v4
                with:
                  node-version: 16
              - uses: actions/setup-node@v4
                with:
                  node-version: ${{ matrix.node }}
              - uses: actions/setup-node@v4
                with:
                  node-version: lts/*
              - uses: actions/setup-node@v4
                with:
                  node-version: 3
    "#};
    similar_asserts::assert_eq!(
        actual: [
            findings(workflow),
            findings_on(workflow, None, BuiltinRuleInputs::default()),
        ],
        expected: [
            vec![finding(
                "support-ends",
                "' v16.x '",
                "support for Node.js 16 ended on 2023-09-11",
                "select a supported Node.js release",
            )],
            Vec::new(),
        ]
    );
}
