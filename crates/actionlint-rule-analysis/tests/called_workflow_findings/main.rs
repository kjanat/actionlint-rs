use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::PermissionGrant;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_rule_analysis::subjects::ReusableWorkflowCall;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallView;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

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

const CALL_SEEN: RuleCode = RuleCode::new("call-seen", Severity::Error);

const CALLER_DECLARES_PERMISSIONS: RuleCode =
    RuleCode::new("caller-declares-permissions", Severity::Error);

struct ReportsEachCallAndThePermissionsItsCallerDeclares;

impl Rule for ReportsEachCallAndThePermissionsItsCallerDeclares {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "reports-each-call",
        "test rule",
        &[&CALL_SEEN, &CALLER_DECLARES_PERMISSIONS],
    );

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        let span = subject.uses.text.span;
        if let PermissionGrant::Declared(_) = context.inherited().permissions {
            report.report(
                &CALLER_DECLARES_PERMISSIONS,
                span,
                "caller declares permissions",
            );
        }
        report.report(&CALL_SEEN, span, "call seen");
    }
}

const CALLER: &str = indoc! {r#"
    on: push
    jobs:
      call:
        permissions:
          contents: read
        uses: ./.github/workflows/called.yml
"#};

const CALLED: &str = indoc! {r#"
    on: workflow_call
    jobs:
      nested:
        uses: ./.github/workflows/leaf.yml
"#};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CalledWorkflow {
    NamedByARequestedPath,
    ReachedOnlyThroughTheCall,
}

fn project_with_a_called_workflow(called_workflow: CalledWorkflow) -> Project {
    let mut builder = ProjectBuilder::new();
    let caller = builder
        .add_document(
            ".github/workflows/ci.yml",
            CALLER,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_document(
            ".github/workflows/called.yml",
            CALLED,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let calls: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.id.document == caller)
        .map(|site| site.id)
        .collect();
    for call in calls {
        builder
            .resolve_uses(call, UsesResolution::ReusableWorkflow(called))
            .unwrap();
    }
    match called_workflow {
        CalledWorkflow::NamedByARequestedPath => {}
        CalledWorkflow::ReachedOnlyThroughTheCall => {
            builder.record_document_reached_only_through_calls(called);
        }
    }
    builder.build()
}

fn analysis_of(project: &Project) -> AnalysisReport {
    let rules = RuleSet::new()
        .with_rule(ReportsEachDocumentWithoutReadingItsCallers)
        .unwrap()
        .with_rule(ReportsEachCallAndThePermissionsItsCallerDeclares)
        .unwrap();
    analyze(project, &rules)
}

fn documents_and_codes(project: &Project) -> Vec<(String, String, Vec<String>)> {
    documents_and_codes_of(project, &analysis_of(project).diagnostics)
}

fn documents_and_codes_of(
    project: &Project,
    diagnostics: &[Diagnostic],
) -> Vec<(String, String, Vec<String>)> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            (
                project
                    .source(diagnostic.origin().source)
                    .unwrap()
                    .name()
                    .to_owned(),
                diagnostic.code().to_string(),
                diagnostic
                    .reported_through()
                    .iter()
                    .map(|call| {
                        project
                            .source(call.source)
                            .unwrap()
                            .slice(call.span)
                            .unwrap()
                            .to_owned()
                    })
                    .collect(),
            )
        })
        .collect()
}

fn finding(document: &str, code: &str, reported_through: &[&str]) -> (String, String, Vec<String>) {
    (
        document.to_owned(),
        code.to_owned(),
        reported_through
            .iter()
            .map(|call| (*call).to_owned())
            .collect(),
    )
}

const CALL_OF_CALLED: &str = "./.github/workflows/called.yml";

#[test]
fn a_workflow_reached_only_through_a_call_reports_only_what_the_call_causes() {
    similar_asserts::assert_eq!(
        actual: documents_and_codes(&project_with_a_called_workflow(
            CalledWorkflow::ReachedOnlyThroughTheCall
        )),
        expected: [
            finding(".github/workflows/ci.yml", "document-seen", &[]),
            finding(".github/workflows/ci.yml", "call-seen", &[]),
            finding(".github/workflows/ci.yml", "caller-declares-permissions", &[]),
            finding(
                ".github/workflows/called.yml",
                "caller-declares-permissions",
                &[CALL_OF_CALLED]
            ),
        ]
    );
}

#[test]
fn a_workflow_reached_only_through_a_call_withholds_what_a_check_of_its_file_reports_by_itself() {
    let project = project_with_a_called_workflow(CalledWorkflow::ReachedOnlyThroughTheCall);
    similar_asserts::assert_eq!(
        actual: documents_and_codes_of(
            &project,
            &analysis_of(&project).findings_withheld_until_the_called_workflow_is_checked
        ),
        expected: [
            finding(".github/workflows/called.yml", "document-seen", &[CALL_OF_CALLED]),
            finding(".github/workflows/called.yml", "call-seen", &[CALL_OF_CALLED]),
        ]
    );
}

#[test]
fn a_called_workflow_that_a_requested_path_names_reports_its_own_findings() {
    similar_asserts::assert_eq!(
        actual: documents_and_codes(&project_with_a_called_workflow(
            CalledWorkflow::NamedByARequestedPath
        )),
        expected: [
            finding(".github/workflows/ci.yml", "document-seen", &[]),
            finding(".github/workflows/ci.yml", "call-seen", &[]),
            finding(".github/workflows/ci.yml", "caller-declares-permissions", &[]),
            finding(".github/workflows/called.yml", "document-seen", &[]),
            finding(".github/workflows/called.yml", "call-seen", &[CALL_OF_CALLED]),
            finding(
                ".github/workflows/called.yml",
                "caller-declares-permissions",
                &[CALL_OF_CALLED]
            ),
        ]
    );
}

#[test]
fn a_check_of_one_workflow_reports_its_local_action_and_leaves_out_what_its_called_workflow_reports_alone()
 {
    let mut builder = ProjectBuilder::new();
    let caller = builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  call:
                    uses: ./.github/workflows/called.yml
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./actions/setup
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_document(
            ".github/workflows/called.yml",
            indoc! {r#"
                on: workflow_call
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "actions/setup/action.yml",
            indoc! {r#"
                name: Setup
                description: Set up the build
                runs:
                  using: composite
                  steps:
                    - run: echo
                      shell: bash
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let action = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: "actions/setup".to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    let sites: Vec<(UsesSiteId, String)> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.id.document == caller)
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (site, reference) in sites {
        let resolution = if reference == CALL_OF_CALLED {
            UsesResolution::ReusableWorkflow(called)
        } else {
            UsesResolution::Action(action)
        };
        builder.resolve_uses(site, resolution).unwrap();
    }
    builder.record_document_reached_only_through_calls(called);
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: documents_and_codes(&project),
        expected: [
            finding(".github/workflows/ci.yml", "document-seen", &[]),
            finding(".github/workflows/ci.yml", "call-seen", &[]),
            finding("actions/setup/action.yml", "document-seen", &[]),
        ]
    );
}
