use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::{BuiltinRuleInputs, builtin_rule_set_with_inputs};
use actionlint_github_runner_compatibility::{
    LifecycleEventKind, LifecycleNotification, LifecyclePolicy, LifecycleSubject,
    NotificationSeverity, NotificationStart,
};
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
        lifecycle_policies: vec![LifecyclePolicy {
            id: "notify-early".to_owned(),
            description: "Notify before support ends.".to_owned(),
            subjects: vec![LifecycleSubject::LanguageRuntimes],
            events: vec![LifecycleEventKind::SupportEnds],
            services: Vec::new(),
            notifications: vec![LifecycleNotification {
                start: NotificationStart::DaysBeforeTheEffectiveDate(days),
                severity: NotificationSeverity::Warning,
            }],
        }],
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
    let policy = |days: u32| LifecyclePolicy {
        id: "enforced-notice".to_owned(),
        description: "Require a notice before support ends.".to_owned(),
        subjects: vec![LifecycleSubject::LanguageRuntimes],
        events: vec![LifecycleEventKind::SupportEnds],
        services: Vec::new(),
        notifications: vec![LifecycleNotification {
            start: NotificationStart::DaysBeforeTheEffectiveDate(days),
            severity: NotificationSeverity::Error,
        }],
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
