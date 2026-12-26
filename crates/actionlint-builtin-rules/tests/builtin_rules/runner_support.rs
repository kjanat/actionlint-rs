use actionlint_builtin_rules::BuiltinRuleInputs;
use actionlint_builtin_rules::builtin_rule_set_with_inputs;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Project;
use actionlint_project_model::RunnerProvider;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::InventoryFreshness;
use actionlint_project_model::runner_inventory_and_support_lifecycle::InventoryRunner;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleNotification;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleRuleLevel;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleSubject;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationStart;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerCapability;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerHostingKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerInventory;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerOperatingSystemKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerSupportCatalog;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerSupportPolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServiceScope;
use actionlint_project_model::runner_inventory_and_support_lifecycle::SupportChange;
use actionlint_project_model::runner_inventory_and_support_lifecycle::SupportState;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::indoc;

use crate::common::ProjectFixture;

#[derive(Debug, Clone, PartialEq, Eq)]
struct RuleFinding {
    rule: String,
    code: String,
    text: String,
    statement: String,
    help: Option<String>,
}

struct Assessment<'workflow> {
    workflow: &'workflow str,
    date: Option<&'workflow str>,
    provider: RunnerProvider,
    inputs: BuiltinRuleInputs,
}

impl<'workflow> Assessment<'workflow> {
    fn of(workflow: &'workflow str) -> Self {
        Self {
            workflow,
            date: Some("2026-12-08"),
            provider: RunnerProvider::GitHubRunnerLabels,
            inputs: BuiltinRuleInputs::default(),
        }
    }

    fn on(self, date: &'workflow str) -> Self {
        Self {
            date: Some(date),
            ..self
        }
    }

    fn without_a_date(self) -> Self {
        Self { date: None, ..self }
    }

    fn on_github_com(self) -> Self {
        Self {
            inputs: BuiltinRuleInputs {
                repository_service: WorkflowService::GitHubCom,
                ..self.inputs
            },
            ..self
        }
    }

    fn notifying_before(self, days: u32, event: LifecycleEventKind) -> Self {
        Self {
            inputs: BuiltinRuleInputs {
                lifecycle_policies: vec![notice_before(days, event)],
                ..self.inputs
            },
            ..self
        }
    }

    fn enforcing_a_notice_before(self, days: u32, event: LifecycleEventKind) -> Self {
        Self {
            inputs: BuiltinRuleInputs {
                enforced_lifecycle_policies: vec![notice_before(days, event)],
                ..self.inputs
            },
            ..self
        }
    }

    fn at_level(self, level: LifecycleRuleLevel) -> Self {
        Self {
            inputs: BuiltinRuleInputs {
                runner_support_level: level,
                ..self.inputs
            },
            ..self
        }
    }

    fn with_inventory(self, inventory: RunnerInventory) -> Self {
        Self {
            provider: RunnerProvider::RunnerInventory(inventory),
            ..self
        }
    }

    fn severities(self, rule: &str) -> Vec<Severity> {
        let (_, report) = self.analysis();
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule().as_str() == rule)
            .map(|diagnostic| diagnostic.severity())
            .collect()
    }

    fn analysis(self) -> (Project, AnalysisReport) {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", self.workflow);
        if let Some(date) = self.date {
            fixture.assessment_date(date);
        }
        fixture.runner_provider(self.provider);
        let project = fixture.build();
        let report = analyze(
            &project,
            &builtin_rule_set_with_inputs(self.inputs).unwrap(),
        );
        (project, report)
    }

    fn findings(self, rule: &str) -> Vec<RuleFinding> {
        let (project, report) = self.analysis();
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule().as_str() == rule)
            .map(|diagnostic| RuleFinding {
                rule: diagnostic.rule().to_string(),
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
}

fn notice_before(days: u32, event: LifecycleEventKind) -> LifecyclePolicy {
    LifecyclePolicy::new(
        "notify-early",
        "Notify before runner support changes.",
        "actionlint.yaml",
        vec![LifecycleSubject::Runners],
        vec![event],
        vec![LifecycleNotification {
            start: NotificationStart::DaysBeforeTheEffectiveDate(days),
            severity: NotificationSeverity::Warning,
        }],
    )
}

fn finding(code: &str, text: &str, statement: &str, help: &str) -> RuleFinding {
    RuleFinding {
        rule: "runner-support".to_owned(),
        code: code.to_owned(),
        text: text.to_owned(),
        statement: statement.to_owned(),
        help: Some(help.to_owned()),
    }
}

const SELF_HOSTED_ARM32: &str =
    include_str!("../../../../tests/fixtures/go-codes/runner-support/self-hosted-arm32.yml");

const SELF_HOSTED_GPU: &str =
    include_str!("../../../../tests/fixtures/go-codes/runner-support/unsupported-without-date.yml");

const NODE_RETIREMENT: &str = "see https://github.blog/changelog/2026-09-23-node-20-is-no-longer-available-in-github-actions/";

fn gpu_inventory(support: Option<RunnerSupportCatalog>) -> RunnerInventory {
    RunnerInventory {
        scope: "octo-org/example".to_owned(),
        freshness: InventoryFreshness::Fresh,
        complete: true,
        runners: vec![InventoryRunner {
            name: "builder".to_owned(),
            hosting: RunnerHostingKind::SelfHosted,
            labels: vec![
                "self-hosted".to_owned(),
                "linux".to_owned(),
                "gpu".to_owned(),
            ],
            group: None,
            operating_system: RunnerOperatingSystemKind::Linux,
            architecture: Some("x64".to_owned()),
        }],
        support,
    }
}

fn gpu_support(initial: SupportState, starts_on: Option<&str>) -> Option<RunnerSupportCatalog> {
    Some(RunnerSupportCatalog {
        fresh_and_complete: true,
        policies: vec![RunnerSupportPolicy {
            id: "gpu-support".to_owned(),
            description: "self-hosted GPU runners".to_owned(),
            url: "https://example.com/support".to_owned(),
            capability: RunnerCapability::JobExecution,
            service: ServiceScope::default(),
            hosting: vec![RunnerHostingKind::SelfHosted],
            operating_systems: Vec::new(),
            architectures: Vec::new(),
            initial,
            changes: starts_on
                .map(|on| SupportChange {
                    on: CalendarDate::parse(on).unwrap(),
                    state: SupportState::Supported,
                })
                .into_iter()
                .collect(),
            announced: None,
        }],
    })
}

#[test]
fn a_self_hosted_arm32_runner_on_github_com_is_unsupported_after_its_retirement() {
    similar_asserts::assert_eq!(
        actual: Assessment::of(SELF_HOSTED_ARM32)
            .on_github_com()
            .findings("runner-support"),
        expected: [finding(
            "unsupported",
            "self-hosted",
            "support for self-hosted ARM32 runners on GitHub.com has ended as of 2026-09-23",
            NODE_RETIREMENT
        )]
    );
    similar_asserts::assert_eq!(
        actual: (
            Assessment::of(SELF_HOSTED_ARM32).findings("runner-support"),
            Assessment::of(SELF_HOSTED_ARM32)
                .on_github_com()
                .without_a_date()
                .findings("runner-support"),
        ),
        expected: (Vec::new(), Vec::new())
    );
}

#[test]
fn an_upcoming_retirement_is_reported_once_a_lifecycle_notification_starts() {
    let upcoming = || {
        Assessment::of(include_str!(
            "../../../../tests/fixtures/go-codes/runner-support/self-hosted-arm32-support-will-end.yml"
        ))
        .on_github_com()
        .on("2026-09-01")
    };
    similar_asserts::assert_eq!(
        actual: upcoming()
            .notifying_before(90, LifecycleEventKind::SupportEnds)
            .findings("runner-support"),
        expected: [finding(
            "support-ends",
            "self-hosted",
            "support for self-hosted ARM32 runners on GitHub.com will end by 2026-09-23",
            NODE_RETIREMENT
        )]
    );
    similar_asserts::assert_eq!(
        actual: (
            upcoming().findings("runner-support"),
            upcoming()
                .notifying_before(10, LifecycleEventKind::SupportEnds)
                .findings("runner-support"),
        ),
        expected: (Vec::new(), Vec::new())
    );
}

#[test]
fn an_enforced_lifecycle_policy_reports_an_upcoming_retirement_once_its_notice_starts() {
    let upcoming = || {
        Assessment::of(include_str!(
            "../../../../tests/fixtures/go-codes/runner-support/self-hosted-arm32-support-will-end.yml"
        ))
        .on_github_com()
        .on("2026-09-01")
    };
    similar_asserts::assert_eq!(
        actual: (
            upcoming()
                .enforcing_a_notice_before(90, LifecycleEventKind::SupportEnds)
                .findings("runner-support"),
            upcoming()
                .enforcing_a_notice_before(10, LifecycleEventKind::SupportEnds)
                .findings("runner-support"),
        ),
        expected: (
            vec![finding(
                "support-ends",
                "self-hosted",
                "support for self-hosted ARM32 runners on GitHub.com will end by 2026-09-23",
                NODE_RETIREMENT
            )],
            Vec::new(),
        )
    );
}

#[test]
fn the_configured_level_fixes_the_severity_of_a_policy_finding_and_an_enforced_policy_raises_it() {
    let upcoming = || {
        Assessment::of(include_str!(
            "../../../../tests/fixtures/go-codes/runner-support/self-hosted-arm32-support-will-end.yml"
        ))
        .on_github_com()
        .on("2026-09-01")
    };
    similar_asserts::assert_eq!(
        actual: [
            upcoming()
                .notifying_before(90, LifecycleEventKind::SupportEnds)
                .severities("runner-support"),
            upcoming()
                .notifying_before(90, LifecycleEventKind::SupportEnds)
                .at_level(LifecycleRuleLevel::Fixed(NotificationSeverity::Error))
                .severities("runner-support"),
            upcoming()
                .notifying_before(90, LifecycleEventKind::SupportEnds)
                .at_level(LifecycleRuleLevel::Off)
                .severities("runner-support"),
            upcoming()
                .notifying_before(90, LifecycleEventKind::SupportEnds)
                .enforcing_a_notice_before(90, LifecycleEventKind::SupportEnds)
                .at_level(LifecycleRuleLevel::Fixed(NotificationSeverity::Information))
                .severities("runner-support"),
            upcoming()
                .enforcing_a_notice_before(90, LifecycleEventKind::SupportEnds)
                .at_level(LifecycleRuleLevel::Off)
                .severities("runner-support"),
        ],
        expected: [
            vec![Severity::Warning],
            vec![Severity::Error],
            Vec::new(),
            vec![Severity::Warning],
            vec![Severity::Warning],
        ]
    );
}

#[test]
fn an_inventory_support_table_reports_the_state_of_the_matching_runners() {
    let example = "see https://example.com/support";
    let cases = [
        (
            gpu_inventory(gpu_support(SupportState::Deprecated, None)),
            None,
            vec![finding(
                "deprecated",
                "self-hosted",
                "support for self-hosted GPU runners is deprecated",
                example,
            )],
        ),
        (
            gpu_inventory(gpu_support(SupportState::Unsupported, Some("2027-01-01"))),
            None,
            vec![finding(
                "unsupported",
                "self-hosted",
                "support for self-hosted GPU runners is scheduled to start on 2027-01-01",
                example,
            )],
        ),
        (
            gpu_inventory(gpu_support(SupportState::Unsupported, None)),
            None,
            vec![finding(
                "unsupported",
                "self-hosted",
                "self-hosted GPU runners is not supported",
                example,
            )],
        ),
        (
            gpu_inventory(gpu_support(SupportState::Unknown, Some("2027-01-01"))),
            Some(LifecycleEventKind::SupportStarts),
            vec![finding(
                "support-starts",
                "self-hosted",
                "support for self-hosted GPU runners is scheduled to start on 2027-01-01",
                example,
            )],
        ),
        (
            gpu_inventory(gpu_support(SupportState::Unknown, Some("2027-01-01"))),
            None,
            vec![],
        ),
        (
            RunnerInventory {
                freshness: InventoryFreshness::Stale,
                ..gpu_inventory(gpu_support(SupportState::Deprecated, None))
            },
            None,
            vec![],
        ),
    ];
    for (inventory, notified_event, expected) in cases {
        let assessment = Assessment::of(SELF_HOSTED_GPU).with_inventory(inventory.clone());
        let assessment = match notified_event {
            Some(event) => assessment.notifying_before(90, event),
            None => assessment,
        };
        similar_asserts::assert_eq!(
            actual: assessment.findings("runner-support"),
            expected: expected,
            "{inventory:?}"
        );
    }
}

#[test]
fn a_hosted_arm32_runner_of_an_inventory_is_deprecated_before_its_retirement() {
    let inventory = RunnerInventory {
        runners: vec![InventoryRunner {
            name: "hosted-arm32".to_owned(),
            hosting: RunnerHostingKind::Hosted,
            labels: vec!["linux-arm32".to_owned()],
            group: None,
            operating_system: RunnerOperatingSystemKind::Linux,
            architecture: Some("arm32".to_owned()),
        }],
        ..gpu_inventory(None)
    };
    similar_asserts::assert_eq!(
        actual: Assessment::of(include_str!(
            "../../../../tests/fixtures/go-codes/runner-support/hosted-arm32-deprecated.yml"
        ))
        .on_github_com()
        .on("2026-11-20")
        .with_inventory(inventory)
        .findings("runner-support"),
        expected: [finding(
            "deprecated",
            "linux-arm32",
            "support for ARM32 job execution on GitHub-hosted Linux and Windows runners is deprecated and will end by 2026-12-08",
            "see https://github.blog/changelog/2026-11-12-actions-for-arm32-linux-windows-retirement/"
        )]
    );
}

#[test]
fn each_matrix_combination_on_a_retired_runner_is_reported_once_at_runs_on() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            strategy:
              matrix:
                runner: [[self-hosted, linux, arm], [self-hosted, linux, arm64]]
                go: ['1.25', '1.26']
            runs-on: ${{ matrix.runner }}
            steps:
              - run: echo ok
    "#};
    similar_asserts::assert_eq!(
        actual: Assessment::of(workflow).on_github_com().findings("runner-support"),
        expected: [finding(
            "unsupported",
            "${{ matrix.runner }}",
            "support for self-hosted ARM32 runners on GitHub.com has ended as of 2026-09-23",
            NODE_RETIREMENT
        )]
    );
}

#[test]
fn a_runner_group_finding_points_at_the_first_label_or_else_at_the_group() {
    let grouped_labels = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: { group: arm-runners, labels: [self-hosted, linux, arm] }
            steps:
              - run: echo ok
    "#};
    let group_only = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: { group: gpu-runners }
            steps:
              - run: echo ok
    "#};
    let grouped_inventory = RunnerInventory {
        runners: vec![InventoryRunner {
            group: Some("gpu-runners".to_owned()),
            ..gpu_inventory(None).runners[0].clone()
        }],
        ..gpu_inventory(gpu_support(SupportState::Deprecated, None))
    };
    let texts = |findings: Vec<RuleFinding>| -> Vec<String> {
        findings.into_iter().map(|found| found.text).collect()
    };
    similar_asserts::assert_eq!(
        actual: (
            texts(
                Assessment::of(grouped_labels)
                    .on_github_com()
                    .findings("runner-support")
            ),
            texts(
                Assessment::of(group_only)
                    .with_inventory(grouped_inventory)
                    .findings("runner-support")
            ),
        ),
        expected: (vec!["self-hosted".to_owned()], vec!["gpu-runners".to_owned()])
    );
}

#[test]
fn an_inventory_reports_a_runs_on_that_no_runner_carries() {
    let workflow = include_str!(
        "../../../../tests/fixtures/go-codes/runner-label/no-runner-matches-inventory.yml"
    );
    let unmatched = |inventory: RunnerInventory| {
        Assessment::of(workflow)
            .with_inventory(inventory)
            .findings("runner-label")
            .into_iter()
            .map(|found| (found.code, found.text, found.statement, found.help))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: unmatched(gpu_inventory(None)),
        expected: [(
            "no-runner-matches-inventory".to_owned(),
            "[self-hosted, linux, tpu]".to_owned(),
            "no runner in the inventory of \"octo-org/example\" carries the labels \"self-hosted\", \"linux\", \"tpu\"".to_owned(),
            Some("fix runs-on, or add a runner that carries these labels to the inventory".to_owned()),
        )]
    );
    similar_asserts::assert_eq!(
        actual: (
            unmatched(RunnerInventory {
                complete: false,
                ..gpu_inventory(None)
            }),
            unmatched(RunnerInventory {
                runners: vec![InventoryRunner {
                    labels: vec!["Self-Hosted".to_owned(), "Linux".to_owned(), "TPU".to_owned()],
                    ..gpu_inventory(None).runners[0].clone()
                }],
                ..gpu_inventory(None)
            }),
        ),
        expected: (Vec::new(), Vec::new())
    );
    let grouped = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: { group: large, labels: [linux] }
            steps:
              - run: echo ok
    "#};
    similar_asserts::assert_eq!(
        actual: Assessment::of(grouped)
            .with_inventory(gpu_inventory(None))
            .findings("runner-label")
            .into_iter()
            .map(|found| found.statement)
            .collect::<Vec<_>>(),
        expected: [
            "no runner in runner group \"large\" in the inventory of \"octo-org/example\" carries the labels \"linux\""
        ]
    );
}

#[test]
fn a_selection_of_several_inventory_runners_is_reported_once_policies_cover_every_runner() {
    let runner = |name: &str, architecture: &str| InventoryRunner {
        name: name.to_owned(),
        architecture: Some(architecture.to_owned()),
        ..gpu_inventory(None).runners.remove(0)
    };
    let with_runners = |runners: Vec<InventoryRunner>| {
        Assessment::of(SELF_HOSTED_GPU)
            .on_github_com()
            .with_inventory(RunnerInventory {
                runners,
                ..gpu_inventory(None)
            })
            .findings("runner-support")
            .into_iter()
            .map(|finding| finding.code)
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            with_runners(vec![runner("first", "arm"), runner("second", "armv7")]),
            with_runners(vec![runner("first", "arm"), runner("second", "x64")]),
        ],
        expected: [vec!["unsupported".to_owned()], Vec::new()]
    );
}
