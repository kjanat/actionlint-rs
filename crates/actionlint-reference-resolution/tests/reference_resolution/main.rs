mod remote_file_cache;
mod remote_references;

use std::io;
use std::path::{Path, PathBuf};

use actionlint_host_interfaces::{
    DirectoryEntry, FileSystem, FileSystemEntryKind, FileSystemError, FileSystemFailure, GitError,
    GitRepository, GitWorkingTreeListing, InMemoryFileSystem, InMemoryRemoteRepositoryFiles,
};
use actionlint_project_discovery::{discover_directory, discover_files};
use actionlint_project_model::{
    ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, Project,
    ReferenceUnavailability, UsesCaller, UsesResolution,
};
use actionlint_reference_resolution::{ResolutionError, resolve_references};

struct OutsideGit;

impl GitRepository for OutsideGit {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Resolved {
    Manifest {
        directory: String,
        manifest: String,
    },
    Dockerfile {
        directory: String,
        dockerfile: String,
    },
    ReusableWorkflow(String),
    Unresolved,
}

fn resolutions(project: &Project) -> Vec<(String, Resolved)> {
    project
        .uses_sites()
        .into_iter()
        .map(|site| {
            let resolved = match project.uses_resolution(site.location) {
                Some(UsesResolution::Action(action)) => {
                    let action = project.action(action).unwrap();
                    let ActionIdentity::DirectoryInProject { path } = &action.identity else {
                        panic!("local actions are directories: {action:?}");
                    };
                    match action.declaration {
                        ActionDeclaration::ManifestFile { manifest } => Resolved::Manifest {
                            directory: path.clone(),
                            manifest: project
                                .document(manifest)
                                .unwrap()
                                .source()
                                .name()
                                .to_owned(),
                        },
                        ActionDeclaration::DockerfileWithoutManifest { dockerfile } => {
                            Resolved::Dockerfile {
                                directory: path.clone(),
                                dockerfile: project.source(dockerfile).unwrap().name().to_owned(),
                            }
                        }
                        ActionDeclaration::ContainerImageInUses { .. } => {
                            panic!("local actions have files")
                        }
                    }
                }
                Some(UsesResolution::ReusableWorkflow(document)) => Resolved::ReusableWorkflow(
                    project
                        .document(document)
                        .unwrap()
                        .source()
                        .name()
                        .to_owned(),
                ),
                Some(UsesResolution::DependsOnCallerCheckout) => {
                    panic!("local resolution never depends on a caller checkout")
                }
                None => Resolved::Unresolved,
            };
            (site.specification.text.value.clone(), resolved)
        })
        .collect()
}

fn manifest(directory: &str, name: &str) -> Resolved {
    Resolved::Manifest {
        directory: directory.to_owned(),
        manifest: name.to_owned(),
    }
}

const WORKFLOW: &str = "on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: ./actions/setup
      - uses: $/actions/setup/
      - uses: ./docker-only
      - uses: ./missing
      - uses: ./../outside
      - uses: ./.github/workflows
      - uses: actions/checkout@v4
  call:
    uses: ./.github/workflows/reusable.yml
  call-manifest:
    uses: ./actions/setup/action.yml
  call-missing:
    uses: ./.github/workflows/missing.yml
  call-remote:
    uses: octo/repo/.github/workflows/w.yml@v1
";

const COMPOSITE_MANIFEST: &str = "name: setup
runs:
  using: composite
  steps:
    - uses: ./actions/inner
      shell: bash
";

fn repository() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file(
            "repo/.github/workflows/reusable.yml",
            "on: workflow_call\njobs: {}\n",
        )
        .with_file("repo/.github/workflows/action.yml", "on: push\njobs: {}\n")
        .with_file("repo/actions/setup/action.yml", COMPOSITE_MANIFEST)
        .with_file(
            "repo/actions/inner/action.yaml",
            "name: inner\nruns:\n  using: node24\n  main: index.js\n",
        )
        .with_file("repo/docker-only/Dockerfile", "FROM alpine\n")
}

#[test]
fn a_discovered_repository_resolves_its_local_references() {
    let discovered = discover_directory(&repository(), &OutsideGit, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &repository(),
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    assert_eq!(
        resolutions(&project),
        [
            (
                "./actions/setup".to_owned(),
                manifest("actions/setup", "repo/actions/setup/action.yml")
            ),
            (
                "$/actions/setup/".to_owned(),
                manifest("actions/setup", "repo/actions/setup/action.yml")
            ),
            (
                "./docker-only".to_owned(),
                Resolved::Dockerfile {
                    directory: "docker-only".to_owned(),
                    dockerfile: "repo/docker-only/Dockerfile".to_owned()
                }
            ),
            ("./missing".to_owned(), Resolved::Unresolved),
            ("./../outside".to_owned(), Resolved::Unresolved),
            (
                "./.github/workflows".to_owned(),
                manifest(".github/workflows", "repo/.github/workflows/action.yml")
            ),
            ("actions/checkout@v4".to_owned(), Resolved::Unresolved),
            (
                "./.github/workflows/reusable.yml".to_owned(),
                Resolved::ReusableWorkflow("repo/.github/workflows/reusable.yml".to_owned())
            ),
            (
                "./actions/setup/action.yml".to_owned(),
                Resolved::Unresolved
            ),
            (
                "./.github/workflows/missing.yml".to_owned(),
                Resolved::Unresolved
            ),
            (
                "octo/repo/.github/workflows/w.yml@v1".to_owned(),
                Resolved::Unresolved
            ),
            (
                "./actions/inner".to_owned(),
                manifest("actions/inner", "repo/actions/inner/action.yaml")
            ),
        ]
    );
    let setup = project
        .documents()
        .iter()
        .find(|document| document.source().name() == "repo/actions/setup/action.yml")
        .unwrap();
    assert_eq!(setup.role(), DocumentRole::ActionManifestByFileName);
    let first_site = project.uses_sites()[0];
    assert!(matches!(first_site.caller, UsesCaller::Step(_)));
    let unavailable: Vec<(&str, &ReferenceUnavailability)> = project
        .unavailable_references()
        .iter()
        .map(|unavailable| (unavailable.reference.as_str(), &unavailable.reason))
        .collect();
    assert_eq!(
        unavailable,
        [
            (
                "./missing",
                &ReferenceUnavailability::NothingFoundAtReference
            ),
            (
                "actions/checkout@v4",
                &ReferenceUnavailability::NothingFoundAtReference
            ),
            (
                "octo/repo/.github/workflows/w.yml@v1",
                &ReferenceUnavailability::NothingFoundAtReference
            ),
        ]
    );
}

#[test]
fn a_named_workflow_loads_the_manifests_its_steps_reference() {
    let file_system = repository();
    let discovered = discover_files(
        &file_system,
        &OutsideGit,
        Path::new("repo"),
        &[PathBuf::from("repo/.github/workflows/ci.yml")],
    )
    .unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let loaded: Vec<(String, DocumentKind, bool)> = project
        .documents()
        .iter()
        .map(|document| {
            (
                document.source().name().to_owned(),
                document.kind(),
                matches!(document.role(), DocumentRole::ActionReferencedByUses { .. }),
            )
        })
        .collect();
    assert_eq!(
        loaded,
        [
            (
                "repo/.github/workflows/ci.yml".to_owned(),
                DocumentKind::Workflow,
                false
            ),
            (
                "repo/actions/setup/action.yml".to_owned(),
                DocumentKind::ActionManifest,
                true
            ),
            (
                "repo/.github/workflows/action.yml".to_owned(),
                DocumentKind::ActionManifest,
                true
            ),
            (
                "repo/.github/workflows/reusable.yml".to_owned(),
                DocumentKind::Workflow,
                false
            ),
            (
                "repo/actions/inner/action.yaml".to_owned(),
                DocumentKind::ActionManifest,
                true
            ),
        ]
    );
    let DocumentRole::ActionReferencedByUses { caller } = project.documents()[1].role() else {
        panic!("the setup manifest is referenced by a step");
    };
    assert_eq!(caller.document, project.documents()[0].id());
    let DocumentRole::ReusableWorkflowReferencedByUses { caller } = project.documents()[3].role()
    else {
        panic!("the reusable workflow is referenced by a job");
    };
    assert_eq!(caller.document, project.documents()[0].id());
    assert_eq!(
        resolutions(&project)
            .into_iter()
            .filter(|(text, _)| text.starts_with("./.github/workflows/"))
            .collect::<Vec<_>>(),
        [
            (
                "./.github/workflows/reusable.yml".to_owned(),
                Resolved::ReusableWorkflow("repo/.github/workflows/reusable.yml".to_owned())
            ),
            (
                "./.github/workflows/missing.yml".to_owned(),
                Resolved::Unresolved
            ),
        ]
    );
}

struct UnreadableManifests(InMemoryFileSystem);

impl FileSystem for UnreadableManifests {
    fn entry_kind(&self, path: &Path) -> Result<Option<FileSystemEntryKind>, FileSystemError> {
        self.0.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.0.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        if path.ends_with("action.yml") {
            return Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
            ));
        }
        self.0.read_text_file(path)
    }
}

#[test]
fn a_manifest_that_cannot_be_read_stops_resolution() {
    let file_system = repository();
    let discovered = discover_files(
        &file_system,
        &OutsideGit,
        Path::new("repo"),
        &[PathBuf::from("repo/.github/workflows/ci.yml")],
    )
    .unwrap();
    let error = resolve_references(
        discovered,
        &UnreadableManifests(file_system),
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        ResolutionError::FileSystem(FileSystemError::new(
            Path::new("repo/actions/setup/action.yml"),
            FileSystemFailure::Io(io::ErrorKind::PermissionDenied)
        ))
    );
    assert_eq!(
        error.to_string(),
        "repo/actions/setup/action.yml: permission denied"
    );
    assert_eq!(
        ResolutionError::Project {
            path: PathBuf::from("repo"),
            error: actionlint_project_model::ProjectBuilderError::TooManySources,
        }
        .to_string(),
        "repo: the project has more sources than u32 ids"
    );
}
