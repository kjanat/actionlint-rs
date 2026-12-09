use actionlint_project_model::{
    Action, ActionContract, ActionDeclaration, ActionExecutionFileKey, ActionIdentity,
    DocumentKind, DocumentOrigin, DocumentRole, InvocationKind, JobReference, ProjectBuilder,
    ProjectBuilderError, ReferenceUnavailability, RepositoryFileMode, RepositoryFileScope,
    RepositoryPathPresence, UnavailableReference, UnknownRepositoryPathPresence, UsesCaller,
    UsesResolution, UsesSiteId, action_execution_files, repository_path_in_action_directory,
};
use actionlint_source_text::{ByteOffset, SourceId, Span};
use actionlint_template_tree::TemplateProblemKind;
use actionlint_workflow_lowering::{LoweringProblem, LoweringProblemKind};
use actionlint_workflow_model::{Document, UsesOccurrenceIndex};
use indoc::indoc;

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

#[test]
fn documents_are_parsed_lowered_and_keep_their_role() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "ci.yml",
            WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "local/action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let dockerfile = builder
        .add_source("docker/Dockerfile", "FROM alpine\n")
        .unwrap();
    builder.add_repository_file("run.sh", RepositoryFileMode::ExecutableFile);
    assert_eq!(
        builder.repository_file_scope(),
        RepositoryFileScope::WholeRepository
    );
    builder.record_repository_file_scope(RepositoryFileScope::SuppliedFilesOnly);
    let project = builder.build();
    assert_eq!(
        project.repository_file_scope(),
        RepositoryFileScope::SuppliedFilesOnly
    );

    assert_eq!(workflow.source(), SourceId::new(0));
    assert_eq!(manifest.source(), SourceId::new(1));
    assert_eq!(dockerfile, SourceId::new(2));
    assert_eq!(project.documents().len(), 2);
    let workflow_document = project.document(workflow).unwrap();
    assert_eq!(workflow_document.id(), workflow);
    assert_eq!(workflow_document.kind(), DocumentKind::Workflow);
    assert_eq!(
        workflow_document.role(),
        DocumentRole::WorkflowInWorkflowsDirectory
    );
    assert!(workflow_document.workflow().is_some());
    assert!(workflow_document.action_manifest().is_none());
    assert!(matches!(
        workflow_document.model(),
        Some(Document::WorkflowFile(_))
    ));
    assert!(workflow_document.problems().lowering_problems.is_empty());
    let manifest_document = project.document(manifest).unwrap();
    assert!(manifest_document.action_manifest().is_some());
    assert!(manifest_document.workflow().is_none());
    assert_eq!(
        manifest_document.role(),
        DocumentRole::ActionReferencedByUses
    );
    assert_eq!(
        project.source(dockerfile).unwrap().name(),
        "docker/Dockerfile"
    );
    assert_eq!(
        project.source(manifest.source()).unwrap().name(),
        "local/action.yml"
    );
    assert!(project.source(SourceId::new(9)).is_none());
    assert_eq!(
        project.repository_file_mode("run.sh"),
        Some(RepositoryFileMode::ExecutableFile)
    );
    assert_eq!(project.repository_file_mode("other.sh"), None);
}

#[test]
fn uses_sites_cover_job_steps_parallel_steps_composite_steps_and_job_calls() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "ci.yml",
            WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let sites = builder.uses_sites();
    let described: Vec<(&str, bool)> = sites
        .iter()
        .map(|site| {
            (
                site.specification.text.value.as_str(),
                matches!(site.caller, UsesCaller::Step(_)),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("./local", true),
            ("./nested", true),
            ("./.github/workflows/reusable.yml", false),
            ("./inner", true),
        ]
    );
    assert!(
        sites[..3]
            .iter()
            .all(|site| site.location.document == workflow)
    );
    assert_eq!(sites[3].location.document, manifest);
    let UsesCaller::Job(JobReference { document, job_span }) = sites[2].caller else {
        panic!("{:?}", sites[2].caller)
    };
    assert_eq!(document, workflow);
    assert_eq!(
        &WORKFLOW[job_span.start().to_usize()..job_span.start().to_usize() + 4],
        "uses"
    );
}

#[test]
fn actions_resolutions_and_contracts() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "ci.yml",
            WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "action.yml",
            MANIFEST,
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
    let sites: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect();
    builder
        .resolve_uses(sites[0], UsesResolution::Action(declared))
        .unwrap();
    builder
        .resolve_uses(sites[1], UsesResolution::DependsOnCallerCheckout)
        .unwrap();
    builder
        .resolve_uses(sites[2], UsesResolution::ReusableWorkflow(workflow))
        .unwrap();
    let project = builder.build();

    assert_eq!(
        project.uses_resolution(sites[0]),
        Some(UsesResolution::Action(declared))
    );
    assert_eq!(
        project.uses_resolution(sites[1]),
        Some(UsesResolution::DependsOnCallerCheckout)
    );
    assert_eq!(
        project.uses_resolution(sites[2]),
        Some(UsesResolution::ReusableWorkflow(workflow))
    );
    for site in &sites {
        assert_eq!(project.uses_site(*site).map(|found| found.id), Some(*site));
    }
    assert_eq!(
        project
            .uses_site(UsesSiteId {
                occurrence: UsesOccurrenceIndex::new(99),
                ..sites[0]
            })
            .map(|found| found.id),
        None
    );
    assert_eq!(project.uses_resolution(sites[3]), None);
    assert_eq!(project.uses_sites().len(), 4);
    let contract = |action| project.action_contract(project.action(action).unwrap());
    let ActionContract::Declared { manifest } = contract(declared) else {
        panic!("{:?}", contract(declared))
    };
    assert_eq!(manifest.inputs.as_ref().unwrap().declarations.len(), 1);
    assert_eq!(contract(unavailable), ActionContract::ManifestUnavailable);
    assert_eq!(contract(from_dockerfile), ActionContract::Undeclared);
    assert_eq!(contract(from_registry), ActionContract::Undeclared);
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
    assert!(document.model().is_none());
    assert!(project.uses_sites().is_empty());
    assert!(document.problems().completeness.is_complete());
    assert_eq!(
        document.problems().lowering_problems,
        [LoweringProblem::source_without_yaml_document()]
    );
    assert_eq!(
        LoweringProblem::source_without_yaml_document(),
        LoweringProblem {
            span: Span::empty_at(ByteOffset::ZERO),
            kind: LoweringProblemKind::NoYamlDocument,
        }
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
    assert_eq!(
        missing_manifest,
        Err(ProjectBuilderError::UnknownDocument(foreign_manifest))
    );
    assert_eq!(
        missing_manifest.unwrap_err().to_string(),
        "source 3 is not a document of the project"
    );
    let workflow_as_manifest = builder.add_action(Action {
        identity: ActionIdentity::DirectoryInProject {
            path: ".".to_owned(),
        },
        declaration: ActionDeclaration::ManifestFile { manifest: workflow },
    });
    assert_eq!(
        workflow_as_manifest,
        Err(ProjectBuilderError::ManifestDeclarationIsNotAnActionManifest(workflow))
    );
    assert_eq!(
        workflow_as_manifest.unwrap_err().to_string(),
        "source 0 is not an action manifest"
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
    assert_eq!(
        unknown_action,
        Err(ProjectBuilderError::UnknownAction(far_action))
    );
    assert_eq!(
        unknown_action.unwrap_err().to_string(),
        "the action is not part of the project"
    );
    assert_eq!(
        builder.resolve_uses(location, UsesResolution::ReusableWorkflow(foreign_manifest)),
        Err(ProjectBuilderError::UnknownDocument(foreign_manifest))
    );
    let nowhere = UsesSiteId {
        document: workflow,
        occurrence: UsesOccurrenceIndex::new(99),
        invocation: InvocationKind::StepCallsAction,
    };
    let unknown_location = builder.resolve_uses(nowhere, UsesResolution::DependsOnCallerCheckout);
    assert_eq!(
        unknown_location,
        Err(ProjectBuilderError::UnknownUsesSite(nowhere))
    );
    assert_eq!(
        unknown_location.unwrap_err().to_string(),
        "source 0 has no uses value of a step with occurrence index 99"
    );
    let job_site_at_a_step = UsesSiteId {
        invocation: InvocationKind::JobCallsReusableWorkflow,
        ..location
    };
    let wrong_invocation =
        builder.resolve_uses(job_site_at_a_step, UsesResolution::LocalWorkflowFileMissing);
    assert_eq!(
        wrong_invocation,
        Err(ProjectBuilderError::UnknownUsesSite(job_site_at_a_step))
    );
    assert_eq!(
        wrong_invocation.unwrap_err().to_string(),
        "source 0 has no uses value of a job with occurrence index 0"
    );
    assert_eq!(
        job_site_at_a_step.invocation,
        InvocationKind::JobCallsReusableWorkflow
    );
    let unavailable = |site| UnavailableReference {
        site,
        reference: "octo/act@v1".to_owned(),
        reason: ReferenceUnavailability::NotCachedWhileOffline,
    };
    assert_eq!(
        builder.record_unavailable_reference(unavailable(nowhere)),
        Err(ProjectBuilderError::UnknownUsesSite(nowhere))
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
    assert_eq!(project.unavailable_references(), [unavailable(location)]);
    assert_eq!(
        project.unavailable_reference(location),
        Some(&unavailable(location))
    );
    assert_eq!(project.unavailable_reference(job_site_at_a_step), None);
    assert_eq!(
        project.document(remote).unwrap().origin(),
        DocumentOrigin::RemoteRepositoryFile
    );
    assert_eq!(
        project.document(workflow).unwrap().origin(),
        DocumentOrigin::ProjectFile
    );
}

#[test]
fn builder_errors_describe_size_limits() {
    let too_large = actionlint_source_text::SourceTextTooLarge {
        length_in_bytes: 5_000_000_000,
    };
    assert_eq!(
        ProjectBuilderError::SourceTextTooLarge(too_large).to_string(),
        "source text has 5000000000 bytes, the limit is 4294967295 bytes"
    );
    assert_eq!(
        ProjectBuilderError::TooManySources.to_string(),
        "the project has more sources than u32 ids"
    );
}

#[test]
fn repository_path_presence_and_document_paths_are_recorded_facts() {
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
    assert_eq!(
        builder.record_document_repository_path(foreign, "b.yml"),
        Err(ProjectBuilderError::UnknownDocument(foreign))
    );
    let project = builder.build();
    assert_eq!(
        project.document_repository_path(manifest),
        Some("actions/build/action.yml")
    );
    assert_eq!(project.document_repository_path(foreign), None);
    assert_eq!(
        project.repository_path_presence("actions/build/dist/index.js"),
        RepositoryPathPresence::Present
    );
    assert_eq!(
        project.repository_path_presence("gone.js"),
        RepositoryPathPresence::Absent
    );
    assert_eq!(
        project.repository_path_presence("dist/ignored.js"),
        RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile
    );
    assert_eq!(
        project.repository_path_presence("never-inspected.js"),
        RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::NotInspected)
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
    assert_eq!(
        execution_files_of(indoc! {r#"
                name: n
                description: d
                runs: {using: node24, pre: setup.js, main: main.js, post: ''}
            "#}),
        [
            (ActionExecutionFileKey::Main, "main.js".to_owned()),
            (ActionExecutionFileKey::Pre, "setup.js".to_owned()),
        ]
    );
    assert_eq!(
        execution_files_of(indoc! {r#"
                name: n
                description: d
                runs: {using: docker, image: build/Dockerfile}
            "#}),
        [(ActionExecutionFileKey::Image, "build/Dockerfile".to_owned())]
    );
    assert_eq!(
        execution_files_of(indoc! {r#"
                name: n
                description: d
                runs: {using: docker, image: docker://alpine}
            "#}),
        []
    );
    assert_eq!(
        execution_files_of(indoc! {r#"
            name: n
            description: d
            runs: {using: docker, image: alpine}
        "#}),
        []
    );
    assert_eq!(
        execution_files_of(indoc! {r#"
            name: n
            description: d
            runs: {using: composite, steps: []}
        "#}),
        []
    );
    assert_eq!(
        execution_files_of(indoc! {r#"
        name: n
        description: d
    "#}),
        []
    );
    assert_eq!(
        ["main", "pre", "post", "image"],
        [
            ActionExecutionFileKey::Main,
            ActionExecutionFileKey::Pre,
            ActionExecutionFileKey::Post,
            ActionExecutionFileKey::Image
        ]
        .map(ActionExecutionFileKey::key_name)
    );
}

#[test]
fn execution_file_paths_resolve_from_the_action_directory() {
    assert_eq!(
        repository_path_in_action_directory("action.yml", "dist/index.js"),
        Some("dist/index.js".to_owned())
    );
    assert_eq!(
        repository_path_in_action_directory("actions/build/action.yml", "./dist//index.js"),
        Some("actions/build/dist/index.js".to_owned())
    );
    assert_eq!(
        repository_path_in_action_directory("actions/build/action.yml", "../shared/main.js"),
        Some("actions/shared/main.js".to_owned())
    );
    assert_eq!(
        repository_path_in_action_directory("action.yml", "../outside.js"),
        None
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
    assert_eq!(nesting_depth_problems(DocumentKind::Workflow, 50), []);
    assert_eq!(
        nesting_depth_problems(DocumentKind::Workflow, 51),
        exceeded(50)
    );
    assert_eq!(
        nesting_depth_problems(DocumentKind::Workflow, 100),
        exceeded(50)
    );
    assert_eq!(
        nesting_depth_problems(DocumentKind::Workflow, 101),
        exceeded(50)
    );
    assert_eq!(nesting_depth_problems(DocumentKind::ActionManifest, 50), []);
    assert_eq!(nesting_depth_problems(DocumentKind::ActionManifest, 51), []);
    assert_eq!(
        nesting_depth_problems(DocumentKind::ActionManifest, 100),
        []
    );
    assert_eq!(
        nesting_depth_problems(DocumentKind::ActionManifest, 101),
        exceeded(100)
    );
}
