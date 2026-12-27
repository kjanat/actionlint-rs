use actionlint_diagnostic::IncompletenessNote;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionId;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_rule_analysis::subjects::RunScript;
use actionlint_rule_analysis::subjects::RunScriptView;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model_queries::RunnerPlatform;
use indoc::formatdoc;
use indoc::indoc;

fn file_on_github(repository: &str, path: &str, git_ref: &str) -> RemoteFileLocation {
    let (owner, name) = repository.split_once('/').unwrap();
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: name.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

const REMOTE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

const DOCUMENT_SEEN: RuleCode = RuleCode::new("document-seen", Severity::Error);

struct ReportsEachDocumentWithoutReadingItsCallers;

impl Rule for ReportsEachDocumentWithoutReadingItsCallers {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-each-document", "test rule", &[&DOCUMENT_SEEN]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        report.report(
            &DOCUMENT_SEEN,
            subject.source().full_span(),
            "document seen",
        );
    }
}

const SCRIPT_ON_LINUX: RuleCode = RuleCode::new("script-on-linux", Severity::Error);

struct ReportsEachScriptThatACallerRunsOnLinux;

impl Rule for ReportsEachScriptThatACallerRunsOnLinux {
    type Subject = RunScript;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-scripts-on-linux", "test rule", &[&SCRIPT_ON_LINUX]);

    fn check<'project>(
        &self,
        subject: &RunScriptView<'project>,
        context: &RuleContext<'project, RunScript>,
        report: &mut Reporter,
    ) {
        if context.inherited().runner.platform == RunnerPlatform::MacOsOrLinux {
            report.report(&SCRIPT_ON_LINUX, subject.step.span, "script on Linux");
        }
    }
}

fn add_calling_workflow(builder: &mut ProjectBuilder, text: &str) {
    builder
        .add_document(
            ".github/workflows/ci.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
}

fn add_remote_action(builder: &mut ProjectBuilder, repository: &str, manifest: &str) -> ActionId {
    let manifest = builder
        .add_remote_document(
            &file_on_github(
                &format!("octo-org/{repository}"),
                "action.yml",
                REMOTE_COMMIT,
            ),
            manifest,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: repository.to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap()
}

fn resolve_each_uses_that_names(builder: &mut ProjectBuilder, uses: &str, action: ActionId) {
    let sites: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.specification.text.value == uses)
        .map(|site| site.id)
        .collect();
    assert_ne!(sites, Vec::new(), "no uses names {uses}");
    for site in sites {
        builder
            .resolve_uses(site, UsesResolution::Action(action))
            .unwrap();
    }
}

fn text_at(project: &Project, location: Location) -> String {
    project
        .source(location.source)
        .unwrap()
        .slice(location.span)
        .unwrap()
        .to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FindingWithItsCalls {
    document: String,
    reported_through: Vec<String>,
}

fn finding(document: &str, reported_through: &[&str]) -> FindingWithItsCalls {
    FindingWithItsCalls {
        document: document.to_owned(),
        reported_through: reported_through
            .iter()
            .map(|call| (*call).to_owned())
            .collect(),
    }
}

fn findings_with_their_calls(
    project: &Project,
    report: &AnalysisReport,
) -> Vec<FindingWithItsCalls> {
    report
        .diagnostics
        .iter()
        .map(|diagnostic| FindingWithItsCalls {
            document: project
                .source(diagnostic.origin().source)
                .unwrap()
                .name()
                .to_owned(),
            reported_through: diagnostic
                .reported_through()
                .iter()
                .map(|call| text_at(project, *call))
                .collect(),
        })
        .collect()
}

fn analyzed(project: &Project) -> AnalysisReport {
    let rules = RuleSet::new()
        .with_rule(ReportsEachDocumentWithoutReadingItsCallers)
        .unwrap();
    analyze(project, &rules)
}

#[test]
fn a_remote_action_that_fails_to_parse_leaves_a_note_at_the_call_and_its_finding_names_the_call() {
    let broken = format!("octo-org/broken@{REMOTE_COMMIT}");
    let mut builder = ProjectBuilder::new();
    add_calling_workflow(
        &mut builder,
        &formatdoc!(
            r#"
                on: push
                permissions: {{}}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: {broken}
            "#
        ),
    );
    let broken_action = add_remote_action(&mut builder, "broken", "");
    resolve_each_uses_that_names(&mut builder, &broken, broken_action);
    let project = builder.build();
    let report = analyzed(&project);
    similar_asserts::assert_eq!(
        actual: findings_with_their_calls(&project, &report),
        expected: [
            finding(".github/workflows/ci.yml", &[]),
            finding(
                &format!("github.com/octo-org/broken/action.yml@{REMOTE_COMMIT}"),
                &[&broken]
            ),
        ]
    );
    let notes: Vec<(String, Vec<String>)> = report
        .completeness
        .notes()
        .into_iter()
        .map(|note| match note {
            IncompletenessNote::Reason { reason, locations } => (
                reason.to_owned(),
                locations
                    .iter()
                    .map(|location| text_at(&project, *location))
                    .collect(),
            ),
            IncompletenessNote::Unevaluated { .. } => panic!("{note:?}"),
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: notes,
        expected: [(
            format!(
                "\"{broken}\": not checked (fails to parse)"
            ),
            vec![broken.clone()]
        )]
    );
}

#[test]
fn a_finding_in_a_remote_action_called_from_another_remote_action_names_the_call_in_the_project() {
    let outer = format!("octo-org/outer@{REMOTE_COMMIT}");
    let broken = format!("octo-org/broken@{REMOTE_COMMIT}");
    let mut builder = ProjectBuilder::new();
    add_calling_workflow(
        &mut builder,
        &formatdoc!(
            r#"
                on: push
                permissions: {{}}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: {outer}
            "#
        ),
    );
    let outer_action = add_remote_action(
        &mut builder,
        "outer",
        &formatdoc!(
            r#"
                name: Outer
                description: Call the broken action
                runs:
                  using: composite
                  steps:
                    - uses: {broken}
            "#
        ),
    );
    let broken_action = add_remote_action(&mut builder, "broken", "");
    resolve_each_uses_that_names(&mut builder, &outer, outer_action);
    resolve_each_uses_that_names(&mut builder, &broken, broken_action);
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: findings_with_their_calls(&project, &analyzed(&project)),
        expected: [
            finding(".github/workflows/ci.yml", &[]),
            finding(
                &format!("github.com/octo-org/outer/action.yml@{REMOTE_COMMIT}"),
                &[&outer]
            ),
            finding(
                &format!("github.com/octo-org/broken/action.yml@{REMOTE_COMMIT}"),
                &[&outer]
            ),
        ]
    );
}

#[test]
fn a_finding_in_a_remote_action_from_a_rule_that_reads_no_caller_names_every_call_in_the_project() {
    let by_tag = "octo-org/shared@v1";
    let by_commit = format!("octo-org/shared@{REMOTE_COMMIT}");
    let mut builder = ProjectBuilder::new();
    add_calling_workflow(
        &mut builder,
        &formatdoc!(
            r#"
                on: push
                permissions: {{}}
                jobs:
                  ubuntu:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: {by_tag}
                  windows:
                    runs-on: windows-latest
                    steps:
                      - uses: {by_commit}
            "#
        ),
    );
    let shared_action = add_remote_action(
        &mut builder,
        "shared",
        indoc! {r#"
            name: Deprecated command
            description: Print a deprecated command
            runs:
              using: composite
              steps:
                - run: echo "::set-output name=answer::42"
                  shell: bash
        "#},
    );
    resolve_each_uses_that_names(&mut builder, by_tag, shared_action);
    resolve_each_uses_that_names(&mut builder, &by_commit, shared_action);
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: findings_with_their_calls(&project, &analyzed(&project)),
        expected: [
            finding(".github/workflows/ci.yml", &[]),
            finding(
                &format!("github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}"),
                &[by_tag, &by_commit]
            ),
        ]
    );
}

/// The rule names the calls from the job that runs the script on, and that job can be in the remote
/// workflow.
#[test]
fn a_finding_that_one_job_of_a_remote_workflow_causes_names_the_calls_of_that_workflow_as_well() {
    let mut builder = ProjectBuilder::new();
    add_calling_workflow(
        &mut builder,
        include_str!("fixtures/direct-calls-and-a-call-of-a-remote-workflow-workflow.yml"),
    );
    let flows = builder
        .add_remote_document(
            &file_on_github("octo-org/flows", ".github/workflows/build.yml", "v1"),
            include_str!("fixtures/remote-workflow-that-calls-an-action-on-linux-workflow.yml"),
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    let shared_action = add_remote_action(
        &mut builder,
        "shared",
        include_str!("fixtures/one-script-action.yml"),
    );
    let call_of_the_workflow = "octo-org/flows/.github/workflows/build.yml@v1";
    let calls_with_direct_linux = [
        "octo-org/shared@on-linux",
        call_of_the_workflow,
        "octo-org/shared@on-linux-in-the-remote-workflow",
    ];
    let every_call_of_the_action = [
        "octo-org/shared@on-windows",
        "octo-org/shared@on-linux",
        "octo-org/shared@on-windows-in-the-remote-workflow",
        "octo-org/shared@on-linux-in-the-remote-workflow",
    ];
    for uses in every_call_of_the_action {
        resolve_each_uses_that_names(&mut builder, uses, shared_action);
    }
    let site = builder
        .uses_sites()
        .iter()
        .find(|site| site.specification.text.value == call_of_the_workflow)
        .map(|site| site.id)
        .unwrap();
    builder
        .resolve_uses(site, UsesResolution::ReusableWorkflow(flows))
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsEachScriptThatACallerRunsOnLinux)
        .unwrap();
    let mut findings = findings_with_their_calls(&project, &analyze(&project, &rules));
    for finding in &mut findings {
        finding.reported_through.sort_unstable();
    }
    let mut expected = finding(
        &format!("github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}"),
        &calls_with_direct_linux,
    );
    expected.reported_through.sort_unstable();
    similar_asserts::assert_eq!(actual: findings, expected: [expected]);
}
