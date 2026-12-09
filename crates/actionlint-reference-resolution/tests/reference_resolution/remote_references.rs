use indoc::indoc;
use std::path::Path;

use actionlint_host_interfaces::{
    CommitId, InMemoryFileSystem, InMemoryRemoteRepositoryFiles, RemoteFileLocation,
    RemoteRepository, RemoteRepositoryHost, RemoteRetrievalFailure, RemoteRevision,
};
use actionlint_project_discovery::discover_directory_selecting;
use actionlint_project_model::{
    ActionDeclaration, ActionIdentity, DocumentOrigin, DocumentRole, Project,
    ReferenceUnavailability, UsesResolution,
};
use actionlint_reference_resolution::resolve_references;
use actionlint_workflow_model::{ActionHost, RepositoryReference};

use crate::OutsideGit;

pub fn location(owner: &str, repository: &str, git_ref: &str, path: &str) -> RemoteFileLocation {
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

fn resolved(workflow: &str, remote: &InMemoryRemoteRepositoryFiles) -> Project {
    let file_system =
        InMemoryFileSystem::new().with_file("repo/.github/workflows/ci.yml", workflow);
    let discovered =
        discover_directory_selecting(&file_system, &OutsideGit, Path::new("repo"), &|_| true)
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
                            assert_eq!(image, declared);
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
                    assert_eq!(unavailable.reference, site.specification.text.value);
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
fn a_step_resolves_an_action_manifest_from_the_remote_repository() {
    let action_yml = location("octo", "act", "v1", "action.yml");
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(&action_yml, MANIFEST);
    let project = resolved(&workflow_with_steps(&["octo/act@v1"]), &remote);
    assert_eq!(
        outcomes(&project),
        [(
            "octo/act@v1".to_owned(),
            Outcome::Manifest {
                action: reference("octo", "act", None, "v1"),
                document: "github.com/octo/act/action.yml@v1".to_owned()
            }
        )]
    );
    assert_eq!(remote.fetches(), [action_yml]);
    let manifest = &project.documents()[1];
    assert_eq!(manifest.origin(), DocumentOrigin::RemoteRepositoryFile);
    assert_eq!(manifest.role(), DocumentRole::ActionReferencedByUses);
    assert!(manifest.action_manifest().is_some());
    assert_eq!(project.documents()[0].origin(), DocumentOrigin::ProjectFile);
}

#[test]
fn an_action_yaml_manifest_is_the_fallback_inside_a_subdirectory() {
    let remote = InMemoryRemoteRepositoryFiles::new().with_file(
        &location("octo", "tools", "v2", "lint/action.yaml"),
        MANIFEST,
    );
    let project = resolved(&workflow_with_steps(&["octo/tools/lint@v2"]), &remote);
    assert_eq!(
        outcomes(&project),
        [(
            "octo/tools/lint@v2".to_owned(),
            Outcome::Manifest {
                action: reference("octo", "tools", Some("lint"), "v2"),
                document: "github.com/octo/tools/lint/action.yaml@v2".to_owned()
            }
        )]
    );
    assert_eq!(
        remote.fetches(),
        [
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
    assert_eq!(
        outcomes(&project),
        [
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
    assert_eq!(project.documents().len(), 1);
}

#[test]
fn a_local_directory_with_a_lowercase_dockerfile_is_an_action() {
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            workflow_with_steps(&["./lower"]),
        )
        .with_file("repo/lower/dockerfile", "FROM alpine\n");
    let discovered =
        discover_directory_selecting(&file_system, &OutsideGit, Path::new("repo"), &|_| true)
            .unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let site = project.uses_sites()[0];
    let Some(UsesResolution::Action(action)) = project.uses_resolution(site.id) else {
        panic!("./lower resolves to an action");
    };
    let ActionDeclaration::DockerfileWithoutManifest { dockerfile } =
        project.action(action).unwrap().declaration
    else {
        panic!("./lower is declared by its Dockerfile");
    };
    assert_eq!(
        project.source(dockerfile).unwrap().name(),
        "repo/lower/dockerfile"
    );
}

#[test]
fn a_job_resolves_a_reusable_workflow_from_the_remote_repository() {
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
    assert_eq!(
        outcomes(&project),
        [(
            "octo/flows/.github/workflows/build.yml@v1".to_owned(),
            Outcome::Workflow("github.com/octo/flows/.github/workflows/build.yml@v1".to_owned())
        )]
    );
    assert_eq!(remote.fetches(), [workflow_file]);
    let workflow = &project.documents()[1];
    assert_eq!(
        workflow.role(),
        DocumentRole::ReusableWorkflowReferencedByUses
    );
    assert_eq!(workflow.origin(), DocumentOrigin::RemoteRepositoryFile);
    assert!(workflow.workflow().is_some());
}

#[test]
fn a_missing_repository_or_ref_is_a_typed_unavailable_reference() {
    let remote = InMemoryRemoteRepositoryFiles::new()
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
    let nothing_found = Outcome::Unavailable(ReferenceUnavailability::NothingFoundAtReference);
    assert_eq!(
        outcomes(&project),
        [
            ("octo/missing@v1".to_owned(), nothing_found.clone()),
            ("octo/act@v9".to_owned(), nothing_found.clone()),
            (
                "octo/act/.github/workflows/missing.yml@v1".to_owned(),
                nothing_found
            ),
        ]
    );
    assert_eq!(
        remote.resolutions(),
        [
            location("octo", "missing", "v1", "").revision,
            location("octo", "act", "v9", "").revision,
            location("octo", "act", "v1", "").revision,
        ]
    );
    assert_eq!(
        remote.fetches(),
        [location(
            "octo",
            "act",
            "v1",
            ".github/workflows/missing.yml"
        )]
    );
}

#[test]
fn retrieval_failures_are_typed_unavailable_references() {
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_failure(
            &location("octo", "act", "v1", "action.yml"),
            RemoteRetrievalFailure::UnexpectedStatus { status: 503 },
        )
        .with_failure(
            &location("octo", "docker", "v1", "Dockerfile"),
            RemoteRetrievalFailure::NotCachedWhileOffline,
        )
        .with_failure(
            &location("octo", "flows", "v1", "w.yml"),
            RemoteRetrievalFailure::Transport {
                detail: "connection refused".to_owned(),
            },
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
                uses: octo/flows/w.yml@v1
        "#},
        &remote,
    );
    assert_eq!(
        outcomes(&project),
        [
            (
                "octo/act@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::RetrievalFailed {
                    detail: "the server answered with status 503".to_owned()
                })
            ),
            (
                "octo/docker@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::NotCachedWhileOffline)
            ),
            (
                "octo/flows/w.yml@v1".to_owned(),
                Outcome::Unavailable(ReferenceUnavailability::RetrievalFailed {
                    detail: "the request failed: connection refused".to_owned()
                })
            ),
        ]
    );
}

#[test]
fn container_images_unresolvable_repositories_and_other_hosts_are_never_fetched() {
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
    assert_eq!(
        outcomes(&project),
        [
            ("docker://alpine:3".to_owned(), container.clone()),
            ("docker://alpine:3".to_owned(), container),
            ("org with space/repo@v2".to_owned(), Outcome::Unresolved),
            ("self:octo/act@v1".to_owned(), host),
            ("octo@v1".to_owned(), Outcome::Unresolved),
        ]
    );
    assert_eq!(remote.fetches(), []);
    let first = project.uses_sites()[0].id;
    let second = project.uses_sites()[1].id;
    assert_eq!(
        project.uses_resolution(first),
        project.uses_resolution(second)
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
    assert_eq!(
        outcomes(&project),
        [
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
        ]
    );
    let fetched_suite = remote
        .fetches()
        .into_iter()
        .filter(|fetched| *fetched == location("octo", "suite", "v3", "action.yml"))
        .count();
    assert_eq!(fetched_suite, 1);
    let mut resolved_revisions = remote.resolutions();
    resolved_revisions.sort();
    assert_eq!(
        resolved_revisions,
        [
            location("octo", "act", "v1", "").revision,
            location("octo", "flows", "v1", "").revision,
            location("octo", "suite", "v3", "").revision,
        ]
    );
}

#[test]
fn the_commit_a_remote_ref_resolves_to_is_recorded_for_its_uses_site() {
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
                project.resolved_commit(site.id),
            )
        })
        .collect();
    assert_eq!(
        commits,
        [
            ("octo/act@v1".to_owned(), Some(tag_commit)),
            (format!("octo/act@{pinned_commit}"), Some(pinned_commit)),
            ("octo/missing@v1".to_owned(), None),
            ("./local".to_owned(), None),
        ]
    );
}
