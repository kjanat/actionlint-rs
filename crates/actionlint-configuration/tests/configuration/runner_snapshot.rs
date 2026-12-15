use actionlint_configuration::{
    RunnerSnapshotPart, RunnerSnapshotProblem, RunnerSupportPolicyDefect, parse_runner_snapshot,
};
use actionlint_github_runner_compatibility::{
    CalendarDate, InventoryFreshness, InventoryRunner, RunnerCapability, RunnerHostingKind,
    RunnerInventory, RunnerOperatingSystemKind, RunnerSupportCatalog, RunnerSupportPolicy,
    ServerVersion, ServiceKind, ServiceScope, SupportChange, SupportState,
};

const SCOPE: &str = "octo-org/example";

fn snapshot_with_content(content: &str) -> String {
    format!(
        r#"{{"content": {content}, "scope": "{SCOPE}", "freshness": "fresh", "complete": true}}"#
    )
}

fn snapshot_with_policy(policy: &str) -> String {
    snapshot_with_content(&format!(
        r#"{{"runners": [], "support": {{"dataset_status": {{"dataset_id": "d", "scope": "{SCOPE}", "freshness": "fresh", "complete": true}}, "policies": [{policy}]}}}}"#
    ))
}

const VALID_POLICY_MEMBERS: &str = r#""id": "p", "description": "d", "url": "https://example.com/support", "capability": "job-execution""#;

fn problem(text: &str) -> Option<RunnerSnapshotProblem> {
    parse_runner_snapshot(text, SCOPE).err()
}

#[test]
fn a_snapshot_gives_its_runners_and_its_support_catalog() {
    similar_asserts::assert_eq!(
        actual: parse_runner_snapshot(
            include_str!("fixtures/runner-snapshot-with-support-catalog.json"),
            SCOPE
        ),
        expected: Ok(RunnerInventory {
            scope: SCOPE.to_owned(),
            freshness: InventoryFreshness::Fresh,
            complete: true,
            runners: vec![
                InventoryRunner {
                    name: "builder".to_owned(),
                    hosting: RunnerHostingKind::SelfHosted,
                    labels: vec!["self-hosted".to_owned(), "linux".to_owned(), "gpu".to_owned()],
                    group: Some("large".to_owned()),
                    operating_system: RunnerOperatingSystemKind::Linux,
                    architecture: Some("x64".to_owned()),
                },
                InventoryRunner {
                    name: "unknown-runner".to_owned(),
                    hosting: RunnerHostingKind::Unknown,
                    labels: Vec::new(),
                    group: None,
                    operating_system: RunnerOperatingSystemKind::Unknown,
                    architecture: None,
                },
            ],
            support: Some(RunnerSupportCatalog {
                policies: vec![RunnerSupportPolicy {
                    id: "gpu-support".to_owned(),
                    description: "self-hosted GPU runners".to_owned(),
                    url: "https://example.com/support".to_owned(),
                    capability: RunnerCapability::JobExecution,
                    service: ServiceScope {
                        kind: Some(ServiceKind::GitHubEnterpriseServer),
                        minimum_version: ServerVersion::parse("3.14"),
                        version_before: ServerVersion::parse("3.18"),
                    },
                    hosting: vec![RunnerHostingKind::SelfHosted],
                    operating_systems: vec![RunnerOperatingSystemKind::Linux],
                    architectures: vec!["arm64".to_owned()],
                    initial: SupportState::Deprecated,
                    changes: CalendarDate::parse("2027-01-01")
                        .map(|on| SupportChange {
                            on,
                            state: SupportState::Unsupported,
                        })
                        .into_iter()
                        .collect(),
                    announced: None,
                }],
                fresh_and_complete: true,
            }),
        })
    );
}

#[test]
fn snapshot_content_is_an_object_a_string_that_holds_one_or_null_for_a_missing_inventory() {
    let inventory = |content: &str| parse_runner_snapshot(&snapshot_with_content(content), SCOPE);
    let one_runner = |inventory: Result<RunnerInventory, RunnerSnapshotProblem>| {
        inventory.map(|inventory| {
            inventory
                .runners
                .into_iter()
                .map(|runner| runner.name)
                .collect::<Vec<_>>()
        })
    };
    similar_asserts::assert_eq!(
        actual: [
            one_runner(inventory(r#"{"runners": [{"name": "a"}]}"#)),
            one_runner(inventory(r#""{\"runners\": [{\"name\": \"a\"}]}""#)),
        ],
        expected: [Ok(vec!["a".to_owned()]), Ok(vec!["a".to_owned()])]
    );
    similar_asserts::assert_eq!(
        actual: [
            inventory("null"),
            inventory(r#""""#),
            parse_runner_snapshot(&format!(r#"{{"scope": "{SCOPE}", "freshness": "fresh"}}"#), SCOPE),
        ],
        expected: [
            Ok(RunnerInventory::missing(SCOPE)),
            Ok(RunnerInventory::missing(SCOPE)),
            Ok(RunnerInventory::missing(SCOPE)),
        ]
    );
}

#[test]
fn a_snapshot_or_inventory_with_an_unknown_member_or_a_wrong_type_is_undecodable() {
    let part = |text: &str| match problem(text) {
        Some(RunnerSnapshotProblem::Undecodable { part, .. }) => Some(part),
        _ => None,
    };
    similar_asserts::assert_eq!(
        actual: [
            part(&format!(r#"{{"scope": "{SCOPE}", "freshness": "fresh", "extra": 1}}"#)),
            part("[]"),
            part(&snapshot_with_content(r#"{"runners": [], "extra": 1}"#)),
            part(&snapshot_with_content("5")),
            part(&snapshot_with_content(r#"{"runners": [{"name": "a", "labels": "x"}]}"#)),
        ],
        expected: [
            Some(RunnerSnapshotPart::Snapshot),
            Some(RunnerSnapshotPart::Snapshot),
            Some(RunnerSnapshotPart::Inventory),
            Some(RunnerSnapshotPart::Inventory),
            Some(RunnerSnapshotPart::Inventory),
        ]
    );
}

#[test]
fn a_snapshot_needs_a_known_freshness_and_the_requested_scope() {
    similar_asserts::assert_eq!(
        actual: [
            problem(&format!(r#"{{"scope": "{SCOPE}", "freshness": "old"}}"#)),
            problem(&format!(r#"{{"scope": "{SCOPE}"}}"#)),
            problem(r#"{"scope": "other/repository", "freshness": "fresh"}"#),
        ],
        expected: [
            Some(RunnerSnapshotProblem::InvalidFreshness { freshness: "old".to_owned() }),
            Some(RunnerSnapshotProblem::InvalidFreshness { freshness: String::new() }),
            Some(RunnerSnapshotProblem::ScopeMismatch {
                snapshot_scope: "other/repository".to_owned(),
                requested_scope: SCOPE.to_owned(),
            }),
        ]
    );
}

#[test]
fn an_inventory_needs_runners_with_unique_names_known_kinds_and_labels_that_are_not_blank() {
    let runner = |members: &str| {
        problem(&snapshot_with_content(&format!(
            r#"{{"runners": [{members}]}}"#
        )))
    };
    similar_asserts::assert_eq!(
        actual: [
            problem(&snapshot_with_content("{}")),
            runner(r#"{"name": " "}"#),
            runner(r#"{"name": "a"}, {"name": "a"}"#),
            runner(r#"{"name": "a", "hosting": "cloud"}"#),
            runner(r#"{"name": "a", "os": "freebsd"}"#),
            runner(r#"{"name": "a", "case_sensitivity": "mixed"}"#),
            runner(r#"{"name": "a", "labels": ["linux", ""]}"#),
        ],
        expected: [
            Some(RunnerSnapshotProblem::MissingRunners),
            Some(RunnerSnapshotProblem::EmptyOrDuplicateRunnerName { name: " ".to_owned() }),
            Some(RunnerSnapshotProblem::EmptyOrDuplicateRunnerName { name: "a".to_owned() }),
            Some(RunnerSnapshotProblem::InvalidRunnerHosting {
                runner: "a".to_owned(),
                hosting: "cloud".to_owned(),
            }),
            Some(RunnerSnapshotProblem::InvalidRunnerOperatingSystem {
                runner: "a".to_owned(),
                operating_system: "freebsd".to_owned(),
            }),
            Some(RunnerSnapshotProblem::InvalidRunnerCaseSensitivity {
                runner: "a".to_owned(),
                case_sensitivity: "mixed".to_owned(),
            }),
            Some(RunnerSnapshotProblem::EmptyRunnerLabel { runner: "a".to_owned() }),
        ]
    );
}

#[test]
fn an_empty_support_catalog_holds_no_policy_and_a_filled_one_needs_an_identity_in_scope() {
    let support = |catalog: &str| {
        parse_runner_snapshot(
            &snapshot_with_content(&format!(r#"{{"runners": [], "support": {catalog}}}"#)),
            SCOPE,
        )
        .map(|inventory| inventory.support)
    };
    similar_asserts::assert_eq!(
        actual: [
            support("{}"),
            support(r#"{"dataset_status": {"dataset_id": "", "scope": "octo-org/example", "freshness": "fresh"}}"#),
            support(r#"{"dataset_status": {"dataset_id": "d", "scope": "other/repository", "freshness": "fresh"}}"#),
            support(r#"{"dataset_status": {"dataset_id": "d", "scope": "octo-org/example", "freshness": "old"}}"#),
            support(r#"{"dataset_status": {"dataset_id": "d", "scope": "octo-org/example", "freshness": "stale", "complete": true}}"#),
        ],
        expected: [
            Ok(Some(RunnerSupportCatalog { policies: Vec::new(), fresh_and_complete: false })),
            Err(RunnerSnapshotProblem::InvalidSupportCatalogIdentity),
            Err(RunnerSnapshotProblem::InvalidSupportCatalogIdentity),
            Err(RunnerSnapshotProblem::InvalidSupportCatalogFreshness { freshness: "old".to_owned() }),
            Ok(Some(RunnerSupportCatalog { policies: Vec::new(), fresh_and_complete: false })),
        ]
    );
}

#[test]
fn a_support_policy_follows_the_limits_of_the_go_support_catalog() {
    use RunnerSupportPolicyDefect as Defect;
    let defect = |members: &str| match problem(&snapshot_with_policy(&format!("{{{members}}}"))) {
        Some(RunnerSnapshotProblem::InvalidSupportPolicy { defect, .. }) => Some(defect),
        _ => None,
    };
    let with_valid = |members: &str| defect(&format!("{VALID_POLICY_MEMBERS}, {members}"));
    similar_asserts::assert_eq!(
        actual: [
            defect(VALID_POLICY_MEMBERS),
            defect(r#""id": "Upper", "description": "d", "url": "https://example.com", "capability": "job-execution""#),
            defect(r#""id": "p", "description": "", "url": "https://example.com", "capability": "job-execution""#),
            defect(r#""id": "p", "description": "d", "url": "https://example.com", "capability": "bad capability""#),
            defect(&format!("{VALID_POLICY_MEMBERS}}}, {{{VALID_POLICY_MEMBERS}")),
            defect(r#""id": "p", "description": "d", "url": "http://example.com", "capability": "job-execution""#),
            defect(r#""id": "p", "description": "d", "url": "https://user@example.com", "capability": "job-execution""#),
            defect(r#""id": "p", "description": "d", "url": "https:///path", "capability": "job-execution""#),
            with_valid(r#""service": {"kind": "gitlab"}"#),
            with_valid(r#""service": {"kind": "github.com", "min_version": "3.14"}"#),
            with_valid(r#""service": {"kind": "ghes", "min_version": "3"}"#),
            with_valid(r#""service": {"kind": "ghes", "min_version": "3.18", "before_version": "3.14"}"#),
            with_valid(r#""hosting": ["hosted", "hosted", "hosted", "hosted"]"#),
            with_valid(r#""hosting": ["cloud"]"#),
            with_valid(r#""os": ["freebsd"]"#),
            with_valid(r#""architectures": ["-arm"]"#),
            with_valid(r#""initial": "retired""#),
            with_valid(r#""changes": [{"on": "2027-02-30", "state": "unsupported"}]"#),
            with_valid(r#""changes": [{"on": "2027-01-01", "state": "retired"}]"#),
            with_valid(r#""changes": [{"on": "2027-01-01", "state": "deprecated"}, {"on": "2027-01-01", "state": "unsupported"}]"#),
        ],
        expected: [
            None,
            Some(Defect::InvalidIdentifierOrDescription),
            Some(Defect::InvalidIdentifierOrDescription),
            Some(Defect::InvalidIdentifierOrDescription),
            Some(Defect::InvalidIdentifierOrDescription),
            Some(Defect::InvalidUrl),
            Some(Defect::InvalidUrl),
            Some(Defect::InvalidUrl),
            Some(Defect::InvalidServiceKind),
            Some(Defect::VersionBoundsWithoutEnterpriseServer),
            Some(Defect::InvalidServiceVersion),
            Some(Defect::EmptyVersionRange),
            Some(Defect::TooManyEntries),
            Some(Defect::InvalidHosting),
            Some(Defect::InvalidOperatingSystem),
            Some(Defect::InvalidArchitecture),
            Some(Defect::InvalidInitialState),
            Some(Defect::InvalidChange),
            Some(Defect::InvalidChange),
            Some(Defect::InvalidChange),
        ]
    );
}
