use indoc::indoc;

use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::ConfigurationProblemKind;
use actionlint::configuration::ExpectedValue;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleNotification;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleSubject;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationStart;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServerVersion;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServiceKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;

use super::parse;
use super::path;
use super::problems_under_their_text;

fn owned_problems(text: &str) -> Vec<(String, ConfigurationProblemKind)> {
    problems_under_their_text(&parse(text, ConfigurationFormat::Yaml), text)
        .into_iter()
        .map(|(under, kind)| (under.to_owned(), kind))
        .collect()
}

#[test]
fn the_repository_service_is_a_name_or_an_enterprise_server_with_a_version() {
    let service = |text: &str| {
        parse(text, ConfigurationFormat::Yaml)
            .configuration
            .repository
            .service
    };
    similar_asserts::assert_eq!(
        actual: [
            service("repository: { service: github.com }"),
            service("repository: { service: github-data-residency }"),
            service("repository: { service: ghes }"),
            service("repository: { service: { kind: ghes, version: '3.14' } }"),
            service("repository: { service: unknown }"),
            service("repository: { service: null }"),
            service("repository: {}"),
        ],
        expected: [
            WorkflowService::GitHubCom,
            WorkflowService::GitHubDataResidency,
            WorkflowService::GitHubEnterpriseServer { version: None },
            WorkflowService::GitHubEnterpriseServer {
                version: ServerVersion::parse("3.14")
            },
            WorkflowService::Unknown,
            WorkflowService::Unknown,
            WorkflowService::Unknown,
        ]
    );
    let service_path = path(&["repository", "service"]);
    similar_asserts::assert_eq!(
        actual: owned_problems(indoc! {r#"
            repository:
              service: gitlab.com
        "#}),
        expected: [(
            "gitlab.com".to_owned(),
            ConfigurationProblemKind::UnknownChoice {
                path: service_path.clone(),
                value: "gitlab.com".to_owned(),
                choices: &["github.com", "github-data-residency", "ghes", "unknown"],
            }
        )]
    );
    similar_asserts::assert_eq!(
        actual: owned_problems(indoc! {r#"
            repository:
              service: { kind: github.com, version: three }
        "#}),
        expected: [
            (
                "github.com".to_owned(),
                ConfigurationProblemKind::UnknownChoice {
                    path: service_path.key("kind"),
                    value: "github.com".to_owned(),
                    choices: &["ghes"],
                }
            ),
            (
                "three".to_owned(),
                ConfigurationProblemKind::InvalidServerVersion {
                    path: service_path.key("version"),
                    text: "three".to_owned(),
                }
            ),
        ]
    );
}

#[test]
fn lifecycle_policies_read_their_match_and_notification_stages() {
    let text = indoc! {r#"
        lint:
          lifecycle:
            policies:
              - id: notify-early
                description: Notify before runner support changes.
                match:
                  subjects: [runners, language-runtimes]
                  events: [support-ends]
                  services: [github.com]
                notifications:
                  - starts: { before: 90d }
                    severity: warning
                  - starts: { on: effective-date }
                    severity: error
    "#};
    let parsed = parse(text, ConfigurationFormat::Yaml);
    similar_asserts::assert_eq!(actual: parsed.problems, expected: []);
    similar_asserts::assert_eq!(
        actual: parsed.configuration.lifecycle_policies,
        expected: [LifecyclePolicy::new(
            "notify-early",
            "Notify before runner support changes.",
            "actionlint.config",
            vec![LifecycleSubject::Runners, LifecycleSubject::LanguageRuntimes],
            vec![LifecycleEventKind::SupportEnds],
            vec![
                LifecycleNotification {
                    start: NotificationStart::DaysBeforeTheEffectiveDate(90),
                    severity: NotificationSeverity::Warning,
                },
                LifecycleNotification {
                    start: NotificationStart::OnTheEffectiveDate,
                    severity: NotificationSeverity::Error,
                },
            ],
        )
        .on_services(vec![ServiceKind::GitHubCom])]
    );
}

#[test]
fn a_lifecycle_policy_with_a_defect_is_a_problem_at_its_setting() {
    let text = indoc! {r#"
        lint:
          lifecycle:
            policies:
              - id: early
                description: d
                match: { subjects: [runners], events: [] }
                notifications:
                  - starts: { before: '90' }
                    severity: loud
                  - starts: { before: 1d, on: effective-date }
                    severity: info
              - id: early
                description: d
                match: { subjects: [planets], events: [support-ends] }
                notifications: [{ starts: { on: effective-date }, severity: info }]
              - id: later
                description: d
                match: { subjects: [runners], events: [support-starts] }
                notifications: [{ starts: { on: effective-date }, severity: info }]
              - id: later
                description: d
                match: { subjects: [runners], events: [support-starts] }
                notifications: [{ starts: { on: effective-date }, severity: info }]
              - description: no id
                match: { subjects: [runners], events: [support-ends] }
                notifications: 3
    "#};
    let policies = path(&["lint", "lifecycle", "policies"]);
    let first = policies.index(0);
    let notifications = first.key("notifications");
    let problems = owned_problems(text);
    let kinds: Vec<ConfigurationProblemKind> =
        problems.iter().map(|(_, kind)| kind.clone()).collect();
    similar_asserts::assert_eq!(
        actual: kinds,
        expected: [
            ConfigurationProblemKind::EmptyList {
                path: first.key("match").key("events"),
            },
            ConfigurationProblemKind::InvalidDayCount {
                path: notifications.index(0).key("starts").key("before"),
                text: "90".to_owned(),
            },
            ConfigurationProblemKind::UnknownChoice {
                path: notifications.index(0).key("severity"),
                value: "loud".to_owned(),
                choices: &["info", "warning", "error"],
            },
            ConfigurationProblemKind::NotExactlyOneKey {
                path: notifications.index(1).key("starts"),
                keys: &["before", "on"],
            },
            ConfigurationProblemKind::UnknownChoice {
                path: policies.index(1).key("match").key("subjects").index(0),
                value: "planets".to_owned(),
                choices: &["runners", "action-runtimes", "language-runtimes"],
            },
            ConfigurationProblemKind::DuplicateLifecyclePolicy {
                path: policies.index(3),
                id: "later".to_owned(),
            },
            ConfigurationProblemKind::UnexpectedValueType {
                path: policies.index(4).key("notifications"),
                expected: ExpectedValue::List,
                found: "a number",
            },
            ConfigurationProblemKind::MissingRequiredKey {
                path: policies.index(4),
                key: "id",
            },
        ]
    );
    similar_asserts::assert_eq!(
        actual: parse(text, ConfigurationFormat::Yaml)
            .configuration
            .lifecycle_policies
            .into_iter()
            .map(|policy| (policy.id, policy.subjects))
            .collect::<Vec<_>>(),
        expected: [
            ("early".to_owned(), vec![]),
            ("later".to_owned(), vec![LifecycleSubject::Runners]),
        ]
    );
}
