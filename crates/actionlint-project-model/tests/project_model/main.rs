use actionlint_project_model::{
    Action, ActionContract, ActionDeclaration, ActionIdentity, DocumentKind, DocumentOrigin,
    DocumentRole, JobReference, ProjectBuilder, ProjectBuilderError, ReferenceUnavailability,
    RepositoryFileMode, StepReference, UnavailableReference, UsesCaller, UsesLocation,
    UsesResolution,
};
use actionlint_source_text::{ByteOffset, SourceId, Span};
use actionlint_workflow_model::Document;

const WORKFLOW: &str = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n      - parallel:\n          - uses: ./nested\n  call:\n    uses: ./.github/workflows/reusable.yml\n";

const MANIFEST: &str = "name: n\ndescription: d\ninputs:\n  who: {}\nruns:\n  using: composite\n  steps:\n    - uses: ./inner\n";

fn span(start: u32, end: u32) -> Span {
    Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}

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
    let caller = StepReference {
        document: workflow,
        step_span: span(0, 1),
    };
    let manifest = builder
        .add_document(
            "local/action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses { caller },
        )
        .unwrap();
    let dockerfile = builder
        .add_source("docker/Dockerfile", "FROM alpine\n")
        .unwrap();
    builder.add_repository_file("run.sh", RepositoryFileMode::ExecutableFile);
    let project = builder.build();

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
        DocumentRole::ActionReferencedByUses { caller }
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
    let sites: Vec<UsesLocation> = builder
        .uses_sites()
        .into_iter()
        .map(|site| site.location)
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
fn a_source_without_a_yaml_document_has_no_model_and_is_incomplete() {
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
    assert_eq!(
        document
            .problems()
            .completeness
            .reasons_for_incompleteness(),
        ["the source holds no YAML document"]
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
    let location = builder.uses_sites()[0].location;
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
    let nowhere = UsesLocation {
        document: workflow,
        span: span(0, 2),
    };
    let unknown_location = builder.resolve_uses(nowhere, UsesResolution::DependsOnCallerCheckout);
    assert_eq!(
        unknown_location,
        Err(ProjectBuilderError::UnknownUsesLocation(nowhere))
    );
    assert_eq!(
        unknown_location.unwrap_err().to_string(),
        "source 0 has no uses value at bytes 0..2"
    );
    let unavailable = |location| UnavailableReference {
        location,
        reference: "octo/act@v1".to_owned(),
        reason: ReferenceUnavailability::NotCachedWhileOffline,
    };
    assert_eq!(
        builder.record_unavailable_reference(unavailable(nowhere)),
        Err(ProjectBuilderError::UnknownUsesLocation(nowhere))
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
