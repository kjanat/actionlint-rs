mod evaluation_points;
mod project_call_graph_and_step_site_settings;

use actionlint_project_model::{
    Action, ActionDeclaration, ActionExecutionFileKey, ActionIdentity, DocumentKind,
    DocumentOrigin, DocumentRole, InvocationKind, JobReference, Project, ProjectBuilder,
    ProjectBuilderError, ProjectCallGraph, ReferenceUnavailability, RepositoryFileMode,
    RepositoryFileScope, RepositoryPathPresence, StepReference, UnavailableReference,
    UnknownRepositoryPathPresence, UsesCaller, UsesResolution, UsesSiteId, action_execution_files,
    repository_path_in_action_directory,
};
use actionlint_source_text::{SourceId, SourceText};
use actionlint_workflow_documents::lowering::LoweringProblem;
use actionlint_workflow_documents::model::{Document, UsesOccurrenceIndex};
use actionlint_workflow_documents::template_tree::TemplateProblemKind;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use indoc::{formatdoc, indoc};

const WORKFLOW: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: ./local
          - parallel:
              - uses: ./nested
      call:
        uses: ./.github/workflows/reusable.yml
"#};

const MANIFEST: &str = indoc! {r#"
    name: n
    description: d
    inputs:
      who: {}
    runs:
      using: composite
      steps:
        - uses: ./inner
"#};

fn model_kind(model: &Document) -> &'static str {
    match model {
        Document::WorkflowFile(_) => "workflow file",
        Document::ActionManifestFile(_) => "action manifest file",
    }
}

#[test]
fn documents_are_parsed_lowered_and_keep_their_role() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "ci.yml",
            indoc! {r#"
                on: push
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
            "local/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps: []
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let dockerfile = builder
        .add_source("docker/Dockerfile", "FROM alpine\n")
        .unwrap();
    builder.add_repository_file("run.sh", RepositoryFileMode::ExecutableFile);
    similar_asserts::assert_eq!(
        actual: builder.repository_file_scope(),
        expected: RepositoryFileScope::WholeRepository
    );
    builder.record_repository_file_scope(RepositoryFileScope::SuppliedFilesOnly);
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: project.repository_file_scope(),
        expected: RepositoryFileScope::SuppliedFilesOnly
    );

    similar_asserts::assert_eq!(
        actual: [workflow.source(), manifest.source(), dockerfile],
        expected: [SourceId::new(0), SourceId::new(1), SourceId::new(2)]
    );
    let documents: Vec<_> = project
        .documents()
        .iter()
        .map(|document| {
            (
                document.source().name(),
                document.id(),
                document.kind(),
                document.role(),
                document.model().map(model_kind),
                document.workflow().map(|_| "workflow"),
                document.action_manifest().map(|_| "action manifest"),
                document.problems().lowering_problems.clone(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: documents,
        expected: [
            (
                "ci.yml",
                workflow,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
                Some("workflow file"),
                Some("workflow"),
                None,
                vec![],
            ),
            (
                "local/action.yml",
                manifest,
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
                Some("action manifest file"),
                None,
                Some("action manifest"),
                vec![],
            ),
        ]
    );
    let source_names: Vec<_> = [dockerfile, manifest.source(), SourceId::new(9)]
        .into_iter()
        .map(|source| project.source(source).map(SourceText::name))
        .collect();
    similar_asserts::assert_eq!(
        actual: source_names,
        expected: [Some("docker/Dockerfile"), Some("local/action.yml"), None]
    );
    similar_asserts::assert_eq!(
        actual: [
            project.repository_file_mode("run.sh"),
            project.repository_file_mode("other.sh"),
        ],
        expected: [Some(RepositoryFileMode::ExecutableFile), None]
    );
}

fn caller_text(project: &Project, caller: UsesCaller) -> (&'static str, &str) {
    let (kind, document, span) = match caller {
        UsesCaller::Step(StepReference {
            document,
            step_span,
        }) => ("step", document, step_span),
        UsesCaller::Job(JobReference { document, job_span }) => ("job", document, job_span),
    };
    let text = project
        .source(document.source())
        .and_then(|source| source.slice(span))
        .unwrap_or_default();
    (kind, text)
}

#[test]
fn uses_sites_cover_job_steps_parallel_steps_composite_steps_and_job_calls() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./local
                      - parallel:
                          - uses: ./nested
                  call:
                    uses: ./.github/workflows/reusable.yml
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_document(
            "action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: ./inner
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let described: Vec<_> = project
        .uses_sites()
        .iter()
        .map(|site| {
            let source = project.source(site.location.document.source());
            (
                source.map(SourceText::name),
                source.and_then(|source| source.slice(site.location.span)),
                site.specification.text.value.as_str(),
                caller_text(&project, site.caller),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (Some("ci.yml"), Some("./local"), "./local", ("step", "uses: ./local")),
            (Some("ci.yml"), Some("./nested"), "./nested", ("step", "uses: ./nested")),
            (
                Some("ci.yml"),
                Some("./.github/workflows/reusable.yml"),
                "./.github/workflows/reusable.yml",
                ("job", "uses: ./.github/workflows/reusable.yml"),
            ),
            (Some("action.yml"), Some("./inner"), "./inner", ("step", "uses: ./inner")),
        ]
    );
}

fn uses_site_named(builder: &ProjectBuilder, specification: &str) -> UsesSiteId {
    builder
        .uses_sites()
        .into_iter()
        .find(|site| site.specification.text.value == specification)
        .map(|site| site.id)
        .unwrap()
}

#[test]
fn actions_resolutions_and_manifests() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./local
                      - uses: ./checkout-dependent
                  call:
                    uses: ./.github/workflows/reusable.yml
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "action.yml",
            indoc! {r#"
                name: n
                description: d
                inputs:
                  who: {}
                runs:
                  using: composite
                  steps:
                    - uses: ./inner
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let unparsable = builder
        .add_document(
            "broken/action.yml",
            "- a\n",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let dockerfile = builder.add_source("Dockerfile", "FROM alpine\n").unwrap();
    let declared = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: ".".to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    let unavailable = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: "broken".to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile {
                manifest: unparsable,
            },
        })
        .unwrap();
    let from_dockerfile = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: "docker".to_owned(),
            },
            declaration: ActionDeclaration::DockerfileWithoutManifest { dockerfile },
        })
        .unwrap();
    let from_registry = builder
        .add_action(Action {
            identity: ActionIdentity::ContainerImage {
                image: "alpine".to_owned(),
            },
            declaration: ActionDeclaration::ContainerImageInUses {
                image: "alpine".to_owned(),
            },
        })
        .unwrap();
    builder
        .resolve_uses(
            uses_site_named(&builder, "./local"),
            UsesResolution::Action(declared),
        )
        .unwrap();
    builder
        .resolve_uses(
            uses_site_named(&builder, "./checkout-dependent"),
            UsesResolution::DependsOnCallerCheckout,
        )
        .unwrap();
    builder
        .resolve_uses(
            uses_site_named(&builder, "./.github/workflows/reusable.yml"),
            UsesResolution::ReusableWorkflow(workflow),
        )
        .unwrap();
    let project = builder.build();

    let resolutions: Vec<_> = project
        .uses_sites()
        .iter()
        .map(|site| {
            (
                site.specification.text.value.as_str(),
                project.uses_site(site.id).map(|found| found.id) == Some(site.id),
                project.uses_resolution(site.id),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: resolutions,
        expected: [
            ("./local", true, Some(UsesResolution::Action(declared))),
            (
                "./checkout-dependent",
                true,
                Some(UsesResolution::DependsOnCallerCheckout)
            ),
            (
                "./.github/workflows/reusable.yml",
                true,
                Some(UsesResolution::ReusableWorkflow(workflow))
            ),
            ("./inner", true, None),
        ]
    );
    similar_asserts::assert_eq!(
        actual: project
            .uses_site(UsesSiteId {
                document: workflow,
                occurrence: UsesOccurrenceIndex::new(99),
                invocation: InvocationKind::StepCallsAction,
            })
            .map(|found| found.id),
        expected: None
    );
    let manifest_of = |action| project.manifest_of_action(project.action(action).unwrap());
    let declared_manifest = project
        .document(manifest)
        .and_then(|document| document.action_manifest())
        .unwrap();
    similar_asserts::assert_eq!(
        actual: [
            manifest_of(declared),
            manifest_of(unavailable),
            manifest_of(from_dockerfile),
            manifest_of(from_registry),
        ],
        expected: [Some(declared_manifest), None, None, None]
    );
}

#[test]
fn a_source_without_a_yaml_document_has_no_model_and_one_lowering_problem() {
    let mut builder = ProjectBuilder::new();
    let empty = builder
        .add_document(
            "empty.yml",
            "",
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    let project = builder.build();
    let document = project.document(empty).unwrap();
    similar_asserts::assert_eq!(actual: document.model().map(model_kind), expected: None);
    let site_ids: Vec<UsesSiteId> = project.uses_sites().iter().map(|site| site.id).collect();
    similar_asserts::assert_eq!(actual: site_ids, expected: []);
    similar_asserts::assert_eq!(
        actual: document.problems().completeness.notes(),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: document.problems().lowering_problems.clone(),
        expected: [LoweringProblem::source_without_yaml_document()]
    );
}

fn yaml_problems_and_model_of(
    kind: DocumentKind,
    text: &str,
) -> (Vec<(YamlSyntaxProblemKind, String)>, Option<&'static str>) {
    let mut builder = ProjectBuilder::new();
    let id = builder
        .add_document("file.yml", text, kind, DocumentRole::DeclaredByCaller(kind))
        .unwrap();
    let project = builder.build();
    let document = project.document(id).unwrap();
    let problems = document
        .problems()
        .yaml_syntax_problems
        .iter()
        .map(|problem| {
            (
                problem.kind.clone(),
                document
                    .source()
                    .slice(problem.span)
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect();
    (problems, document.model().map(model_kind))
}

/// GitHub run 49587896510 rejected a workflow file with "You have an error in your yaml syntax on
/// line 9" and named no later line.
#[test]
fn a_document_whose_yaml_github_rejects_keeps_the_first_rejected_problem_and_no_model() {
    let mut builder = ProjectBuilder::new();
    let broken = builder
        .add_document(
            "broken.yml",
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: &runner ubuntu-latest
                    steps: [
                      - run: echo
                      - uses: ./local
                    unknown: ${{
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let document = project.document(broken).unwrap();
    let problems = document.problems();
    similar_asserts::assert_eq!(
        actual: problems
            .yaml_syntax_problems
            .iter()
            .map(|problem| (
                problem.kind.clone(),
                document.source().slice(problem.span).unwrap_or_default()
            ))
            .collect::<Vec<_>>(),
        expected: [(YamlSyntaxProblemKind::UnterminatedFlowCollection, "[")]
    );
    similar_asserts::assert_eq!(actual: problems.template_problems.clone(), expected: []);
    similar_asserts::assert_eq!(actual: problems.lowering_problems.clone(), expected: []);
    similar_asserts::assert_eq!(actual: document.model().map(model_kind), expected: None);
    let site_ids: Vec<UsesSiteId> = project.uses_sites().iter().map(|site| site.id).collect();
    similar_asserts::assert_eq!(actual: site_ids, expected: []);
}

/// The workflow service accepts `:` inside a plain scalar in a flow collection, and the runner's
/// YamlDotNet rejects it in an action manifest.
#[test]
fn a_yaml_problem_drops_the_model_only_in_the_file_kind_whose_reader_rejects_it() {
    let colon_in_flow_scalar = indoc! {r#"
        name: n
        description: d
        on: push
        jobs: {}
        branding: {icon: a:b}
        runs:
          using: composite
          steps: []
    "#};
    let unused_anchor = indoc! {r#"
        on: push
        jobs: &unused {}
    "#};
    similar_asserts::assert_eq!(
        actual: [
            yaml_problems_and_model_of(DocumentKind::Workflow, colon_in_flow_scalar).1,
            yaml_problems_and_model_of(DocumentKind::ActionManifest, colon_in_flow_scalar).1,
            yaml_problems_and_model_of(DocumentKind::Workflow, unused_anchor).1,
        ],
        expected: [Some("workflow file"), None, Some("workflow file")]
    );
    similar_asserts::assert_eq!(
        actual: yaml_problems_and_model_of(DocumentKind::ActionManifest, colon_in_flow_scalar).0,
        expected: [(
            YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            ":".to_owned()
        )]
    );
}

#[derive(Debug, PartialEq, Eq)]
struct ProblemTextsAndModel {
    yaml_syntax_problems: Vec<String>,
    template_problems: Vec<String>,
    lowering_problems: Vec<String>,
    model: Option<&'static str>,
}

fn problems_and_model_of_workflow(text: &str) -> ProblemTextsAndModel {
    let mut builder = ProjectBuilder::new();
    let id = builder
        .add_document(
            "file.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let document = project.document(id).unwrap();
    let text_under = |span| document.source().slice(span).unwrap_or_default().to_owned();
    let problems = document.problems();
    ProblemTextsAndModel {
        yaml_syntax_problems: problems
            .yaml_syntax_problems
            .iter()
            .map(|problem| text_under(problem.span))
            .collect(),
        template_problems: problems
            .template_problems
            .iter()
            .map(|problem| text_under(problem.span))
            .collect(),
        lowering_problems: problems
            .lowering_problems
            .iter()
            .map(|problem| text_under(problem.span))
            .collect(),
        model: document.model().map(model_kind),
    }
}

fn only_template_problems(template_problems: &[&str]) -> ProblemTextsAndModel {
    ProblemTextsAndModel {
        yaml_syntax_problems: Vec::new(),
        template_problems: template_problems
            .iter()
            .map(|text| (*text).to_owned())
            .collect(),
        lowering_problems: Vec::new(),
        model: None,
    }
}

#[test]
fn a_workflow_with_a_recursive_alias_keeps_the_first_such_alias_and_no_model() {
    let direct = indoc! {r#"
        on: push
        jobs:
          test:
            env: &direct [*direct, *direct]
            unknown: &unused 1
    "#};
    let indirect = indoc! {r#"
        on: push
        jobs:
          test: &outer
            env:
              inner: [*outer]
            unknown: *outer
    "#};
    similar_asserts::assert_eq!(
        actual: [
            problems_and_model_of_workflow(direct),
            problems_and_model_of_workflow(indirect),
        ],
        expected: [
            only_template_problems(&["*direct"]),
            only_template_problems(&["*outer"]),
        ]
    );
}

/// GitHub reads the first document of a workflow file and ignores the later ones: probe
/// `2026-12-16-yaml-error-in-a-later-document`.
#[test]
fn a_yaml_error_after_the_first_document_of_a_workflow_leaves_its_problems_and_model() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
        ---
        foo: [unclosed
    "#};
    let error_in_the_first_document = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
        foo: [unclosed
    "#};
    let error_after_the_root_value = indoc! {r#"
        on: push
        steps: -
    "#};
    similar_asserts::assert_eq!(
        actual: [
            yaml_problems_and_model_of(DocumentKind::Workflow, workflow),
            yaml_problems_and_model_of(DocumentKind::Workflow, error_in_the_first_document),
            yaml_problems_and_model_of(DocumentKind::Workflow, error_after_the_root_value),
        ],
        expected: [
            (vec![], Some("workflow file")),
            (
                vec![(YamlSyntaxProblemKind::UnterminatedFlowCollection, "[".to_owned())],
                None
            ),
            (
                vec![(YamlSyntaxProblemKind::SequenceEntryNotAllowed, "-".to_owned())],
                None
            ),
        ]
    );
}

#[test]
fn a_document_beyond_a_limit_of_this_linter_keeps_its_model_up_to_the_limit() {
    let deeply_nested = formatdoc!(
        r#"
            on: push
            env: {}1{}
        "#,
        "[".repeat(300),
        "]".repeat(300)
    );
    let (problems, model) = yaml_problems_and_model_of(DocumentKind::Workflow, &deeply_nested);
    similar_asserts::assert_eq!(
        actual: (
            problems
                .into_iter()
                .map(|(kind, _)| kind)
                .collect::<Vec<_>>(),
            model
        ),
        expected: (
            vec![YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 256 }],
            Some("workflow file")
        )
    );
}

#[test]
fn a_workflow_checked_alone_has_the_invocation_of_a_workflow_without_callers() {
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
                      - uses: ./local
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
                jobs: {}
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "local/action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let call = UsesSiteId {
        document: caller,
        occurrence: UsesOccurrenceIndex::new(0),
        invocation: InvocationKind::JobCallsReusableWorkflow,
    };
    builder
        .resolve_uses(call, UsesResolution::ReusableWorkflow(called))
        .unwrap();
    builder.record_document_reached_only_through_calls(called);
    builder.record_document_reached_only_through_calls(manifest);
    let project = builder.build();
    let called_workflows = project.workflows_reached_only_through_calls();
    similar_asserts::assert_eq!(
        actual: called_workflows.iter().copied().collect::<Vec<_>>(),
        expected: [called]
    );
    let called_document = project.document(called).unwrap();
    let calls_behind_each_invocation = |call_graph: &ProjectCallGraph<'_>| {
        (
            call_graph
                .workflow_invocations(called_document)
                .iter()
                .map(|invocation| invocation.called_through.len())
                .collect::<Vec<_>>(),
            call_graph.deepest_call_chain_to_workflow(called).len(),
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            calls_behind_each_invocation(&ProjectCallGraph::new(&project)),
            calls_behind_each_invocation(&ProjectCallGraph::with_workflows_checked_alone(
                &project,
                called_workflows
            )),
        ],
        expected: [(vec![1], 1), (vec![0], 0)]
    );
}

#[test]
fn the_builder_rejects_unknown_references() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "ci.yml",
            WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let mut other = ProjectBuilder::new();
    for name in ["one", "two", "three"] {
        other.add_source(name, "").unwrap();
    }
    let foreign_manifest = other
        .add_document(
            "far/action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let missing_manifest = builder.add_action(Action {
        identity: ActionIdentity::DirectoryInProject {
            path: "far".to_owned(),
        },
        declaration: ActionDeclaration::ManifestFile {
            manifest: foreign_manifest,
        },
    });
    similar_asserts::assert_eq!(
        actual: missing_manifest,
        expected: Err(ProjectBuilderError::UnknownDocument(foreign_manifest))
    );
    similar_asserts::assert_eq!(
        actual: missing_manifest.unwrap_err().to_string(),
        expected: "source 3 is not a document of the project"
    );
    let workflow_as_manifest = builder.add_action(Action {
        identity: ActionIdentity::DirectoryInProject {
            path: ".".to_owned(),
        },
        declaration: ActionDeclaration::ManifestFile { manifest: workflow },
    });
    similar_asserts::assert_eq!(
        actual: workflow_as_manifest,
        expected: Err(ProjectBuilderError::ManifestDeclarationIsNotAnActionManifest(workflow))
    );
    similar_asserts::assert_eq!(
        actual: workflow_as_manifest.unwrap_err().to_string(),
        expected: "source 0 is not an action manifest"
    );
    let location = builder.uses_sites()[0].id;
    let mut far_builder = ProjectBuilder::new();
    far_builder.add_source("a", "").unwrap();
    let far_action = far_builder
        .add_action(Action {
            identity: ActionIdentity::ContainerImage {
                image: "alpine".to_owned(),
            },
            declaration: ActionDeclaration::ContainerImageInUses {
                image: "alpine".to_owned(),
            },
        })
        .unwrap();
    let unknown_action = builder.resolve_uses(location, UsesResolution::Action(far_action));
    similar_asserts::assert_eq!(
        actual: unknown_action,
        expected: Err(ProjectBuilderError::UnknownAction(far_action))
    );
    similar_asserts::assert_eq!(
        actual: unknown_action.unwrap_err().to_string(),
        expected: "the action is not part of the project"
    );
    similar_asserts::assert_eq!(
        actual: builder.resolve_uses(location, UsesResolution::ReusableWorkflow(foreign_manifest)),
        expected: Err(ProjectBuilderError::UnknownDocument(foreign_manifest))
    );
    let nowhere = UsesSiteId {
        document: workflow,
        occurrence: UsesOccurrenceIndex::new(99),
        invocation: InvocationKind::StepCallsAction,
    };
    let unknown_location = builder.resolve_uses(nowhere, UsesResolution::DependsOnCallerCheckout);
    similar_asserts::assert_eq!(
        actual: unknown_location,
        expected: Err(ProjectBuilderError::UnknownUsesSite(nowhere))
    );
    similar_asserts::assert_eq!(
        actual: unknown_location.unwrap_err().to_string(),
        expected: "source 0 has no uses value of a step with occurrence index 99"
    );
    let job_site_at_a_step = UsesSiteId {
        invocation: InvocationKind::JobCallsReusableWorkflow,
        ..location
    };
    let wrong_invocation =
        builder.resolve_uses(job_site_at_a_step, UsesResolution::LocalWorkflowFileMissing);
    similar_asserts::assert_eq!(
        actual: wrong_invocation,
        expected: Err(ProjectBuilderError::UnknownUsesSite(job_site_at_a_step))
    );
    similar_asserts::assert_eq!(
        actual: wrong_invocation.unwrap_err().to_string(),
        expected: "source 0 has no uses value of a job with occurrence index 0"
    );
    similar_asserts::assert_eq!(
        actual: job_site_at_a_step.invocation,
        expected: InvocationKind::JobCallsReusableWorkflow
    );
    let unavailable = |site| UnavailableReference {
        site,
        reference: "octo/act@v1".to_owned(),
        reason: ReferenceUnavailability::NotCachedWhileOffline,
    };
    similar_asserts::assert_eq!(
        actual: builder.record_unavailable_reference(unavailable(nowhere)),
        expected: Err(ProjectBuilderError::UnknownUsesSite(nowhere))
    );
    builder
        .record_unavailable_reference(unavailable(location))
        .unwrap();
    let remote = builder
        .add_remote_document(
            "github.com/octo/act/action.yml@v1",
            "name: n\n",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    similar_asserts::assert_eq!(actual: project.unavailable_references(), expected: [unavailable(location)]);
    similar_asserts::assert_eq!(
        actual: project.unavailable_reference(location),
        expected: Some(&unavailable(location))
    );
    similar_asserts::assert_eq!(actual: project.unavailable_reference(job_site_at_a_step), expected: None);
    similar_asserts::assert_eq!(
        actual: project.document(remote).unwrap().origin(),
        expected: DocumentOrigin::RemoteRepositoryFile
    );
    similar_asserts::assert_eq!(
        actual: project.document(workflow).unwrap().origin(),
        expected: DocumentOrigin::ProjectFile
    );
}

#[test]
fn the_error_for_too_many_sources_names_the_id_limit() {
    similar_asserts::assert_eq!(
        actual: ProjectBuilderError::TooManySources.to_string(),
        expected: "the project has more sources than u32 ids"
    );
}

#[test]
fn the_project_records_repository_path_presence_and_document_paths() {
    let mut builder = ProjectBuilder::new();
    let manifest = builder
        .add_document(
            "repo/actions/build/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs: {using: node24, main: dist/index.js}
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    builder
        .record_document_repository_path(manifest, "actions/build/action.yml")
        .unwrap();
    builder.record_repository_path_presence(
        "actions/build/dist/index.js",
        RepositoryPathPresence::Present,
    );
    builder.record_repository_path_presence("gone.js", RepositoryPathPresence::Absent);
    builder.record_repository_path_presence(
        "dist/ignored.js",
        RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile,
    );
    assert!(builder.document(manifest).is_some());
    let mut other = ProjectBuilder::new();
    other.add_source("a", "").unwrap();
    let foreign = other
        .add_document(
            "b.yml",
            "on: push\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    similar_asserts::assert_eq!(
        actual: builder.record_document_repository_path(foreign, "b.yml"),
        expected: Err(ProjectBuilderError::UnknownDocument(foreign))
    );
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: project.document_repository_path(manifest),
        expected: Some("actions/build/action.yml")
    );
    similar_asserts::assert_eq!(actual: project.document_repository_path(foreign), expected: None);
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("actions/build/dist/index.js"),
        expected: RepositoryPathPresence::Present
    );
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("gone.js"),
        expected: RepositoryPathPresence::Absent
    );
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("dist/ignored.js"),
        expected: RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile
    );
    similar_asserts::assert_eq!(
        actual: project.repository_path_presence("never-inspected.js"),
        expected: RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::NotInspected)
    );
}

fn execution_files_of(manifest: &str) -> Vec<(ActionExecutionFileKey, String)> {
    let mut builder = ProjectBuilder::new();
    let document = builder
        .add_document(
            "action.yml",
            manifest,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let manifest = project
        .document(document)
        .unwrap()
        .action_manifest()
        .unwrap();
    action_execution_files(manifest)
        .into_iter()
        .map(|file| (file.key, file.path.to_owned()))
        .collect()
}

#[test]
fn execution_files_are_javascript_entry_points_and_local_dockerfiles() {
    similar_asserts::assert_eq!(
        actual: execution_files_of(indoc! {r#"
                name: n
                description: d
                runs: {using: node24, pre: setup.js, main: main.js, post: ''}
            "#}),
        expected: [
            (ActionExecutionFileKey::Main, "main.js".to_owned()),
            (ActionExecutionFileKey::Pre, "setup.js".to_owned()),
        ]
    );
    similar_asserts::assert_eq!(
        actual: execution_files_of(indoc! {r#"
                name: n
                description: d
                runs: {using: docker, image: build/Dockerfile}
            "#}),
        expected: [(ActionExecutionFileKey::Image, "build/Dockerfile".to_owned())]
    );
    similar_asserts::assert_eq!(
        actual: execution_files_of(indoc! {r#"
                name: n
                description: d
                runs:
                  using: docker
                  image: docker://alpine
            "#}),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: execution_files_of(indoc! {r#"
            name: n
            description: d
            runs: {using: docker, image: alpine}
        "#}),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: execution_files_of(indoc! {r#"
            name: n
            description: d
            runs: {using: composite, steps: []}
        "#}),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: execution_files_of(indoc! {r#"
        name: n
        description: d
    "#}),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: [
            ActionExecutionFileKey::Main,
            ActionExecutionFileKey::Pre,
            ActionExecutionFileKey::Post,
            ActionExecutionFileKey::Image
        ]
        .map(ActionExecutionFileKey::key_name),
        expected: ["main", "pre", "post", "image"]
    );
}

#[test]
fn execution_file_paths_resolve_from_the_action_directory() {
    similar_asserts::assert_eq!(
        actual: repository_path_in_action_directory("action.yml", "dist/index.js"),
        expected: Some("dist/index.js".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: repository_path_in_action_directory("actions/build/action.yml", "./dist//index.js"),
        expected: Some("actions/build/dist/index.js".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: repository_path_in_action_directory("actions/build/action.yml", "../shared/main.js"),
        expected: Some("actions/shared/main.js".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: repository_path_in_action_directory("action.yml", "../outside.js"),
        expected: None
    );
}

fn nesting_depth_problems(kind: DocumentKind, levels: usize) -> Vec<TemplateProblemKind> {
    let (name, role) = match kind {
        DocumentKind::Workflow => ("ci.yml", DocumentRole::WorkflowInWorkflowsDirectory),
        DocumentKind::ActionManifest => ("action.yml", DocumentRole::ActionReferencedByUses),
    };
    let text = format!("{}x{}\n", "[".repeat(levels), "]".repeat(levels));
    let mut builder = ProjectBuilder::new();
    let document = builder.add_document(name, text, kind, role).unwrap();
    let project = builder.build();
    project
        .document(document)
        .unwrap()
        .problems()
        .template_problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect()
}

#[test]
fn a_workflow_nests_fifty_levels_and_an_action_manifest_nests_one_hundred() {
    let exceeded = |limit| vec![TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit }];
    let cases = [
        (DocumentKind::Workflow, 51),
        (DocumentKind::ActionManifest, 51),
        (DocumentKind::ActionManifest, 101),
    ];
    let actual: Vec<_> = cases
        .into_iter()
        .map(|(kind, levels)| ((kind, levels), nesting_depth_problems(kind, levels)))
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            ((DocumentKind::Workflow, 51), exceeded(50)),
            ((DocumentKind::ActionManifest, 51), vec![]),
            ((DocumentKind::ActionManifest, 101), exceeded(100)),
        ]
    );
}

#[test]
fn a_workflow_name_written_as_one_string_literal_expression_declares_the_string() {
    let mut builder = ProjectBuilder::new();
    let declaration = builder
        .workflow_name_declaration(
            ".github/workflows/expression.yml",
            ".github/workflows/expression.yml",
            indoc! {r#"
                name: ${{ 'Deploy' }}
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps: [{run: echo ok}]
            "#},
        )
        .unwrap();
    let project = builder.build();
    let actionlint_project_model::WorkflowNameDeclaration::Read { source, name } = declaration
    else {
        panic!("{declaration:?}");
    };
    let actionlint_project_model::DeclaredWorkflowName::Literal { value, span } = name else {
        panic!("{name:?}");
    };
    similar_asserts::assert_eq!(
        actual: (value.as_str(), project.source(source).unwrap().slice(span).unwrap()),
        expected: ("Deploy", "${{ 'Deploy' }}")
    );
}
