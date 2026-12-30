use indoc::indoc;
use std::path::Path;

use actionlint::host::CachedRevisionResolution;
use actionlint::host::CommitId;
use actionlint::host::CommittedFileLocation;
use actionlint::host::RemoteFileContent;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::host::RemoteRetrievalFailure;
use actionlint::host::RevisionResolution;
use actionlint::loading::ResolutionError;
use actionlint::loading::discover_directory_selecting;
use actionlint::loading::resolve_references;
use actionlint::loading::resolve_references_in_discovered_project;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint::memory::NoGitRepository;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_semantic::RemoteFileLocation;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::cancellation::AnalysisCancellationRequester;
use actionlint_semantic::cancellation::AnalysisCancelled;
use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::DocumentKind;
use actionlint_workflow::model::RepositoryReference;

fn location(owner: &str, repository: &str, git_ref: &str, path: &str) -> RemoteFileLocation {
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: repository.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

fn workflow_with_steps(steps: &[&str]) -> String {
    let mut text = String::from(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
        "#});
    for uses in steps {
        text.push_str(&format!("      - uses: {uses}\n"));
    }
    text
}

fn resolved(workflow: &str, remote: &dyn RemoteRepositoryFiles) -> Project {
    let file_system =
        InMemoryFileSystem::new().with_file("repo/.github/workflows/ci.yml", workflow);
    let discovered =
        discover_directory_selecting(&file_system, &NoGitRepository, Path::new("repo"), &|_| true)
            .unwrap();
    resolve_references(discovered, &file_system, remote).unwrap()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Manifest {
        action: RepositoryReference,
        document: String,
    },
    Dockerfile {
        action: RepositoryReference,
        source: String,
    },
    Container {
        image: String,
    },
    Workflow(String),
    DependsOnCallerCheckout,
    Unavailable(ReferenceUnavailability),
    Unresolved,
}

fn outcomes(project: &Project) -> Vec<(String, Outcome)> {
    project
        .uses_sites()
        .into_iter()
        .map(|site| {
            let unavailable = project
                .unavailable_references()
                .iter()
                .find(|unavailable| unavailable.site == site.id);
            let outcome = match (project.uses_resolution(site.id), unavailable) {
                (Some(UsesResolution::Action(action)), _) => {
                    let action = project.action(action).unwrap();
                    match (&action.identity, &action.declaration) {
                        (
                            ActionIdentity::Repository(reference),
                            ActionDeclaration::ManifestFile { manifest },
                        ) => Outcome::Manifest {
                            action: reference.clone(),
                            document: project
                                .document(*manifest)
                                .unwrap()
                                .source()
                                .name()
                                .to_owned(),
                        },
                        (
                            ActionIdentity::Repository(reference),
                            ActionDeclaration::DockerfileWithoutManifest { dockerfile },
                        ) => Outcome::Dockerfile {
                            action: reference.clone(),
                            source: project.source(*dockerfile).unwrap().name().to_owned(),
                        },
                        (
                            ActionIdentity::ContainerImage { image },
                            ActionDeclaration::ContainerImageInUses { image: declared },
                        ) => {
                            similar_asserts::assert_eq!(actual: image, expected: declared);
                            Outcome::Container {
                                image: image.clone(),
                            }
                        }
                        other => panic!("unexpected action {other:?}"),
                    }
                }
                (Some(UsesResolution::ReusableWorkflow(document)), _) => Outcome::Workflow(
                    project
                        .document(document)
                        .unwrap()
                        .source()
                        .name()
                        .to_owned(),
                ),
                (Some(UsesResolution::DependsOnCallerCheckout), _) => {
                    Outcome::DependsOnCallerCheckout
                }
                (Some(UsesResolution::LocalWorkflowFileMissing), _) => {
                    panic!("a remote reference never names a local workflow file")
                }
                (None, Some(unavailable)) => {
                    similar_asserts::assert_eq!(actual: unavailable.reference, expected: site.specification.text.value);
                    Outcome::Unavailable(unavailable.reason.clone())
                }
                (None, None) => Outcome::Unresolved,
            };
            (site.specification.text.value.clone(), outcome)
        })
        .collect()
}

fn reference(
    owner: &str,
    repository: &str,
    subpath: Option<&str>,
    git_ref: &str,
) -> RepositoryReference {
    RepositoryReference {
        host: ActionHost::DefaultHost,
        owner: owner.to_owned(),
        repository: repository.to_owned(),
        subpath: subpath.map(str::to_owned),
        git_ref: Some(git_ref.to_owned()),
    }
}

fn documents(project: &Project) -> Vec<(&str, DocumentKind, DocumentRole, DocumentOrigin)> {
    project
        .documents()
        .iter()
        .map(|document| {
            (
                document.source().name(),
                document.kind(),
                document.role(),
                document.origin(),
            )
        })
        .collect()
}

const MANIFEST: &str = indoc! {r#"
    name: n
    description: d
    inputs:
      token:
        required: true
    runs:
      using: node24
      main: index.js
"#};

#[test]
fn step_resolves_action_manifest_from_remote_repository() {
    let action_yml = location("octo", "act", "v1", "action.yml");
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(&action_yml, MANIFEST);
    let project = resolved(&workflow_with_steps(&["octo/act@v1"]), &remote);
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [(
            "octo/act@v1".to_owned(),
            Outcome::Manifest {
                action: reference("octo", "act", None, "v1"),
                document: "github.com/octo/act/action.yml@v1".to_owned()
            }
        )]
    );
    similar_asserts::assert_eq!(actual: remote.fetches(), expected: [action_yml]);
    similar_asserts::assert_eq!(
        actual: documents(&project),
        expected: [
            (
                "repo/.github/workflows/ci.yml",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
                DocumentOrigin::ProjectFile
            ),
            (
                "github.com/octo/act/action.yml@v1",
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
                DocumentOrigin::RemoteRepositoryFile
            ),
        ]
    );
}

#[test]
fn action_yaml_manifest_is_fallback_inside_subdirectory() {
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(
        &location("octo", "tools", "v2", "lint/action.yaml"),
        MANIFEST,
    );
    let project = resolved(&workflow_with_steps(&["octo/tools/lint@v2"]), &remote);
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [(
            "octo/tools/lint@v2".to_owned(),
            Outcome::Manifest {
                action: reference("octo", "tools", Some("lint"), "v2"),
                document: "github.com/octo/tools/lint/action.yaml@v2".to_owned()
            }
        )]
    );
    similar_asserts::assert_eq!(
        actual: remote.fetches(),
        expected: [
            location("octo", "tools", "v2", "lint/action.yml"),
            location("octo", "tools", "v2", "lint/action.yaml"),
        ]
    );
}

#[test]
fn a_dockerfile_without_a_manifest_is_an_action_in_either_spelling() {
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(
            &location("octo", "upper", "v1", "Dockerfile"),
            "FROM alpine\n",
        )
        .with_file(
            &location("octo", "lower", "v1", "dockerfile"),
            "FROM alpine\n",
        );
    let project = resolved(
        &workflow_with_steps(&["octo/upper@v1", "octo/lower@v1"]),
        &remote,
    );
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            (
                "octo/upper@v1".to_owned(),
                Outcome::Dockerfile {
                    action: reference("octo", "upper", None, "v1"),
                    source: "github.com/octo/upper/Dockerfile@v1".to_owned()
                }
            ),
            (
                "octo/lower@v1".to_owned(),
                Outcome::Dockerfile {
                    action: reference("octo", "lower", None, "v1"),
                    source: "github.com/octo/lower/dockerfile@v1".to_owned()
                }
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: project.documents().len(), expected: 1);
}

#[test]
fn job_resolves_reusable_workflow_from_remote_repository() {
    let workflow_file = location("octo", "flows", "v1", ".github/workflows/build.yml");
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(
        &workflow_file,
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  name:
                    type: string
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let project = resolved(
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: octo/flows/.github/workflows/build.yml@v1
        "#},
        &remote,
    );
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [(
            "octo/flows/.github/workflows/build.yml@v1".to_owned(),
            Outcome::Workflow("github.com/octo/flows/.github/workflows/build.yml@v1".to_owned())
        )]
    );
    similar_asserts::assert_eq!(actual: remote.fetches(), expected: [workflow_file]);
    similar_asserts::assert_eq!(
        actual: documents(&project),
        expected: [
            (
                "repo/.github/workflows/ci.yml",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
                DocumentOrigin::ProjectFile
            ),
            (
                "github.com/octo/flows/.github/workflows/build.yml@v1",
                DocumentKind::Workflow,
                DocumentRole::ReusableWorkflowReferencedByUses,
                DocumentOrigin::RemoteRepositoryFile
            ),
        ]
    );
}

#[test]
fn a_missing_repository_or_ref_is_a_typed_unavailable_reference() {
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(&location("octo", "act", "HEAD", "action.yml"), MANIFEST)
        .with_file(&location("octo", "act", "v1", "action.yml"), MANIFEST);
    let project = resolved(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/missing@v1
                  - uses: octo/act@v9
              call:
                uses: octo/act/.github/workflows/missing.yml@v1
        "#},
        &remote,
    );
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            (
                "octo/missing@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::RepositoryMissingOrInaccessible)
            ),
            ("octo/act@v9".to_owned(), Outcome::Unavailable(ReferenceUnavailability::RevisionNotFound)),
            (
                "octo/act/.github/workflows/missing.yml@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::WorkflowFileMissing)
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: remote.resolutions(),
        expected: [
            location("octo", "missing", "v1", "").revision,
            location("octo", "missing", "HEAD", "").revision,
            location("octo", "act", "v9", "").revision,
            location("octo", "act", "HEAD", "").revision,
            location("octo", "act", "v1", "").revision,
        ]
    );
    similar_asserts::assert_eq!(
        actual: remote.fetches(),
        expected: [location(
            "octo",
            "act",
            "v1",
            ".github/workflows/missing.yml"
        )]
    );
}

#[test]
fn missing_refs_and_pinned_files_share_one_access_check_per_repository() {
    let pin = "f".repeat(40);
    let private = format!("octo/private@{pin}");
    let public = format!("octo/public@{pin}");
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(&location("octo", "public", "HEAD", "action.yml"), MANIFEST);
    let project = resolved(
        &workflow_with_steps(&[&private, "octo/private@v1", &public, "octo/public@v1"]),
        &remote,
    );
    let unknown = Outcome::Unavailable(ReferenceUnavailability::RepositoryMissingOrInaccessible);
    assert!(
        project
            .uses_sites()
            .iter()
            .all(|site| project.resolved_commit(site.id).is_none())
    );
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            (private, unknown.clone()),
            ("octo/private@v1".to_owned(), unknown),
            (public, Outcome::Unavailable(ReferenceUnavailability::PinnedCommitOrFileMissing)),
            ("octo/public@v1".to_owned(), Outcome::Unavailable(ReferenceUnavailability::RevisionNotFound)),
        ]
    );
    similar_asserts::assert_eq!(
        actual: remote.resolutions().into_iter().filter(|r| r.git_ref == "HEAD").collect::<Vec<_>>(),
        expected: [
            location("octo", "private", "HEAD", "").revision,
            location("octo", "public", "HEAD", "").revision,
        ]
    );
}

#[test]
fn a_pin_and_a_tag_sharing_a_cache_entry_have_different_evidence_for_missing_files() {
    let pin = "f".repeat(40);
    let pinned = format!("octo/act/missing@{pin}");
    let tagged = "octo/act/missing@v1";
    for steps in [[tagged, &pinned], [&pinned, tagged]] {
        let remote = InMemoryRemoteRepositoryFiles::new()
            .with_revision(
                &location("octo", "act", "v1", "").revision,
                CommitId::parse(&pin).unwrap(),
            )
            .with_file(&location("octo", "act", "HEAD", "action.yml"), MANIFEST);
        let project = resolved(&workflow_with_steps(&steps), &remote);
        for site in project.uses_sites() {
            let is_tag = site.specification.text.value == tagged;
            let expected = if is_tag {
                ReferenceUnavailability::ActionFilesMissing
            } else {
                ReferenceUnavailability::PinnedCommitOrFileMissing
            };
            similar_asserts::assert_eq!(actual: project.unavailable_reference(site.id).unwrap().reason, expected: expected);
            similar_asserts::assert_eq!(actual: project.resolved_commit(site.id).is_some(), expected: is_tag);
            assert!(project.commit_for_pin(site.id).is_none());
        }
        similar_asserts::assert_eq!(actual: remote.fetches().len(), expected: 4);
        assert!(actionlint::editor_features::uses_rewrites::uses_rewrites(&project).is_empty());
        let report = actionlint_linter::analysis::analyze(
            &project,
            &actionlint_linter::runner::RuleSet::new()
                .with_rule(actionlint_linter::rules::UnpinnedReference)
                .unwrap(),
        );
        similar_asserts::assert_eq!(actual: report.diagnostics.len(), expected: 1);
        assert!(report.diagnostics[0].fixes().is_empty());
    }
}

#[test]
fn a_missing_self_action_in_a_remote_composite_reaches_the_calling_workflow() {
    for revision in ["main", "1f1b2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c"] {
        let remote = InMemoryRemoteRepositoryFiles::new().with_file(
            &location("octo", "act", revision, "action.yml"),
            indoc! {r#"
                name: Outer
                description: Outer
                runs:
                  using: composite
                  steps:
                    - uses: $/missing
            "#},
        );
        let project = resolved(
            &workflow_with_steps(&[&format!("octo/act@{revision}")]),
            &remote,
        );
        assert!(
            remote
                .resolutions()
                .iter()
                .all(|revision| revision.git_ref != "HEAD")
        );
        let report = actionlint_linter::analysis::analyze(
            &project,
            &actionlint_linter::runner::RuleSet::new()
                .with_rule(actionlint_linter::rules::MissingLocalAction)
                .unwrap(),
        );
        similar_asserts::assert_eq!(actual: report.diagnostics.len(), expected: 1);
        similar_asserts::assert_eq!(actual: report.diagnostics[0].code().as_str(), expected: "local-action-not-found");
        similar_asserts::assert_eq!(actual: report.diagnostics[0].reported_through().len(), expected: 1);
    }
}

#[test]
fn a_pinned_workflow_proves_the_commit_exists_for_a_missing_self_workflow() {
    let pin = "f".repeat(40);
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(
        &location("octo", "flows", &pin, ".github/workflows/outer.yml"),
        "on: workflow_call\njobs:\n  inner:\n    uses: ./.github/workflows/gone.yml\n",
    );
    let project = resolved(
        &format!(
            "on: push\njobs:\n  call:\n    uses: octo/flows/.github/workflows/outer.yml@{pin}\n"
        ),
        &remote,
    );
    assert!(
        remote
            .resolutions()
            .iter()
            .all(|revision| revision.git_ref != "HEAD")
    );
    similar_asserts::assert_eq!(actual: project.unavailable_references().len(), expected: 1);
    similar_asserts::assert_eq!(actual: project.unavailable_references()[0].reason, expected: ReferenceUnavailability::WorkflowFileMissing);
}

#[test]
fn retrieval_failures_are_typed_unavailable_references() {
    let unexpected_status = RemoteRetrievalFailure::UnexpectedStatus { status: 503 };
    let transport = RemoteRetrievalFailure::Transport {
        detail: "connection refused".to_owned(),
    };
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_failure(
            &location("octo", "act", "v1", "action.yml"),
            unexpected_status.clone(),
        )
        .with_failure(
            &location("octo", "docker", "v1", "Dockerfile"),
            RemoteRetrievalFailure::NotCachedWhileOffline,
        )
        .with_failure(
            &location("octo", "flows", "v1", ".github/workflows/w.yml"),
            transport.clone(),
        );
    let project = resolved(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/act@v1
                  - uses: octo/docker@v1
              call:
                uses: octo/flows/.github/workflows/w.yml@v1
        "#},
        &remote,
    );
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            (
                "octo/act@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::RetrievalFailed {
                    detail: unexpected_status.to_string()
                })
            ),
            (
                "octo/docker@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::NotCachedWhileOffline)
            ),
            (
                "octo/flows/.github/workflows/w.yml@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::RetrievalFailed {
                    detail: transport.to_string()
                })
            ),
        ]
    );
}

struct AnswersFromCacheAfterAFailedRefetch {
    commit: CommitId,
    refetch_failure: RemoteRetrievalFailure,
}

impl RemoteRepositoryFiles for AnswersFromCacheAfterAFailedRefetch {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        Ok(RevisionResolution::ServedFromCacheAfterRefetchFailed {
            cached: CachedRevisionResolution::Commit(self.commit.clone()),
            refetch_failure: self.refetch_failure.clone(),
        })
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        Ok(match location.path.as_str() {
            "action.yml" => RemoteFileContent::CachedNotFoundAfterFailedRefetch {
                refetch_failure: self.refetch_failure.clone(),
            },
            _ => RemoteFileContent::Found(MANIFEST.to_owned()),
        })
    }
}

#[test]
fn resolution_records_cached_answer_after_failed_refetch_for_each_uses_site() {
    let commit = "3d3c42e5aac5ba805825da76410c181273ba90b1";
    let refetch_failure = RemoteRetrievalFailure::UnexpectedStatus { status: 503 };
    let remote = AnswersFromCacheAfterAFailedRefetch {
        commit: CommitId::parse(commit).unwrap(),
        refetch_failure: refetch_failure.clone(),
    };
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        workflow_with_steps(&["octo/act@v1", "octo/act@v1"]),
    );
    let discovered =
        discover_directory_selecting(&file_system, &NoGitRepository, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(discovered, &file_system, &remote).unwrap();
    assert!(actionlint::editor_features::uses_rewrites::uses_rewrites(&project).is_empty());
    assert!(
        project
            .uses_sites()
            .iter()
            .all(|site| project.commit_for_pin(site.id).is_none())
    );
    let manifest = Outcome::Manifest {
        action: reference("octo", "act", None, "v1"),
        document: "github.com/octo/act/action.yaml@v1".to_owned(),
    };
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            ("octo/act@v1".to_owned(), manifest.clone()),
            ("octo/act@v1".to_owned(), manifest),
        ]
    );
    let recorded: Vec<(usize, &str, &str)> = project
        .cached_answers_after_refetch_failure()
        .map(|answer| {
            let site = project
                .uses_sites()
                .iter()
                .position(|site| site.id == answer.site)
                .unwrap();
            (
                site,
                answer.remote.as_str(),
                answer.refetch_failure.as_str(),
            )
        })
        .collect();
    let file = format!("github.com/octo/act/action.yml@{commit}");
    let failure = refetch_failure.to_string();
    similar_asserts::assert_eq!(
        actual: recorded,
        expected: [
            (0, file.as_str(), failure.as_str()),
            (0, "octo/act@v1", failure.as_str()),
            (1, file.as_str(), failure.as_str()),
            (1, "octo/act@v1", failure.as_str()),
        ]
    );
}

struct CancelsDuringFirstFetch {
    files: InMemoryRemoteRepositoryFiles,
    requester: AnalysisCancellationRequester,
}

impl RemoteRepositoryFiles for CancelsDuringFirstFetch {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        self.files.resolve_revision(revision)
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        self.requester.request_cancellation();
        self.files.fetch_file(location)
    }
}

#[test]
fn cancellation_during_fetch_stops_resolution_before_next_reference() {
    let first = location("octo", "first", "v1", "action.yml");
    let remote = CancelsDuringFirstFetch {
        files: InMemoryRemoteRepositoryFiles::new()
            .with_file(&first, MANIFEST)
            .with_file(&location("octo", "second", "v1", "action.yml"), MANIFEST),
        requester: AnalysisCancellationRequester::new(),
    };
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        workflow_with_steps(&["octo/first@v1", "octo/second@v1"]),
    );
    let discovered =
        discover_directory_selecting(&file_system, &NoGitRepository, Path::new("repo"), &|_| true)
            .unwrap();
    similar_asserts::assert_eq!(
        actual: resolve_references_in_discovered_project(
            discovered,
            &file_system,
            &remote,
            &remote.requester.cancellation(),
        )
        .map(|_| ()),
        expected: Err(ResolutionError::Cancelled(AnalysisCancelled))
    );
    similar_asserts::assert_eq!(actual: remote.files.fetches(), expected: [first]);
}

#[test]
fn resolution_never_fetches_container_images_unresolvable_repositories_or_other_hosts() {
    let remote = InMemoryRemoteRepositoryFiles::new();
    let project = resolved(
        &workflow_with_steps(&[
            "docker://alpine:3",
            "docker://alpine:3",
            "'org with space/repo@v2'",
            "self:octo/act@v1",
            "octo@v1",
        ]),
        &remote,
    );
    let container = Outcome::Container {
        image: "alpine:3".to_owned(),
    };
    let host = Outcome::Unavailable(ReferenceUnavailability::HostNotSupported);
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            ("docker://alpine:3".to_owned(), container.clone()),
            ("docker://alpine:3".to_owned(), container),
            ("org with space/repo@v2".to_owned(), Outcome::Unresolved),
            ("self:octo/act@v1".to_owned(), host),
            ("octo@v1".to_owned(), Outcome::Unresolved),
        ]
    );
    similar_asserts::assert_eq!(actual: remote.fetches(), expected: []);
    let first = project.uses_sites()[0].id;
    let second = project.uses_sites()[1].id;
    similar_asserts::assert_eq!(
        actual: project.uses_resolution(first),
        expected: project.uses_resolution(second)
    );
}

#[test]
fn references_inside_remote_documents_resolve_against_their_declaring_revision() {
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(
            &location("octo", "suite", "v3", "action.yml"),
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: ./from-caller
                    - uses: $/inner
                    - uses: $/../outside
                    - uses: octo/act@v1
            "#},
        )
        .with_file(
            &location("octo", "suite", "v3", "inner/action.yml"),
            MANIFEST,
        )
        .with_file(&location("octo", "act", "v1", "action.yml"), MANIFEST)
        .with_file(
            &location("octo", "flows", "v1", ".github/workflows/outer.yml"),
            indoc! {r#"
                on: workflow_call
                jobs:
                  nested:
                    uses: ./.github/workflows/inner.yml
                  outside:
                    uses: ./../outside.yml
                  elsewhere:
                    uses: ./reusable/elsewhere.yml
                  steps:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./local
            "#},
        )
        .with_file(
            &location("octo", "flows", "v1", ".github/workflows/inner.yml"),
            indoc! {r#"
                on: workflow_call
                jobs: {}
            "#},
        )
        .with_file(
            &location("octo", "flows", "v1", "reusable/elsewhere.yml"),
            indoc! {r#"
                on: workflow_call
                jobs: {}
            "#},
        );
    let project = resolved(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/suite@v3
                  - uses: octo/suite@v3
              call:
                uses: octo/flows/.github/workflows/outer.yml@v1
        "#},
        &remote,
    );
    similar_asserts::assert_eq!(
        actual: outcomes(&project),
        expected: [
            (
                "octo/suite@v3".to_owned(),
                Outcome::Manifest {
                    action: reference("octo", "suite", None, "v3"),
                    document: "github.com/octo/suite/action.yml@v3".to_owned()
                }
            ),
            (
                "octo/suite@v3".to_owned(),
                Outcome::Manifest {
                    action: reference("octo", "suite", None, "v3"),
                    document: "github.com/octo/suite/action.yml@v3".to_owned()
                }
            ),
            (
                "octo/flows/.github/workflows/outer.yml@v1".to_owned(),
                Outcome::Workflow(
                    "github.com/octo/flows/.github/workflows/outer.yml@v1".to_owned()
                )
            ),
            ("./from-caller".to_owned(), Outcome::DependsOnCallerCheckout),
            (
                "$/inner".to_owned(),
                Outcome::Manifest {
                    action: reference("octo", "suite", Some("inner"), "v3"),
                    document: "github.com/octo/suite/inner/action.yml@v3".to_owned()
                }
            ),
            (
                "$/../outside".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::PathLeavesTheRepository)
            ),
            (
                "octo/act@v1".to_owned(),
                Outcome::Manifest {
                    action: reference("octo", "act", None, "v1"),
                    document: "github.com/octo/act/action.yml@v1".to_owned()
                }
            ),
            ("./local".to_owned(), Outcome::DependsOnCallerCheckout),
            (
                "./.github/workflows/inner.yml".to_owned(),
                Outcome::Workflow(
                    "github.com/octo/flows/.github/workflows/inner.yml@v1".to_owned()
                )
            ),
            ("./../outside.yml".to_owned(), Outcome::Unresolved),
            ("./reusable/elsewhere.yml".to_owned(), Outcome::Unresolved),
        ]
    );
    let fetched_suite = remote
        .fetches()
        .into_iter()
        .filter(|fetched| *fetched == location("octo", "suite", "v3", "action.yml"))
        .count();
    similar_asserts::assert_eq!(actual: fetched_suite, expected: 1);
    let mut resolved_revisions = remote.resolutions();
    resolved_revisions.sort();
    similar_asserts::assert_eq!(
        actual: resolved_revisions,
        expected: [
            location("octo", "act", "v1", "").revision,
            location("octo", "flows", "v1", "").revision,
            location("octo", "suite", "v3", "").revision,
        ]
    );
}

#[test]
fn resolution_records_remote_ref_commit_for_its_uses_site() {
    let tag_commit = "08c6903cd8c0fde910a37f88322edcfb5dd907a8";
    let pinned_commit = "1f1b2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c";
    let tagged = location("octo", "act", "v1", "action.yml");
    let pinned = location("octo", "act", pinned_commit, "action.yml");
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_revision(&tagged.revision, CommitId::parse(tag_commit).unwrap())
        .with_file(&tagged, MANIFEST)
        .with_file(&pinned, MANIFEST);
    let project = resolved(
        &workflow_with_steps(&[
            "octo/act@v1",
            &format!("octo/act@{pinned_commit}"),
            "octo/missing@v1",
            "./local",
        ]),
        &remote,
    );
    let commits: Vec<(String, Option<&str>)> = project
        .uses_sites()
        .into_iter()
        .map(|site| {
            (
                site.specification.text.value.clone(),
                project.resolved_commit(site.id).map(CommitId::as_str),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: commits,
        expected: [
            ("octo/act@v1".to_owned(), Some(tag_commit)),
            (format!("octo/act@{pinned_commit}"), Some(pinned_commit)),
            ("octo/missing@v1".to_owned(), None),
            ("./local".to_owned(), None),
        ]
    );
}
