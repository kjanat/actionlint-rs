use indoc::indoc;
mod remote_file_cache;
mod remote_references;

use std::io;
use std::path::{Path, PathBuf};

use actionlint_analysis_cancellation::{
    AnalysisCancellation, AnalysisCancellationRequester, AnalysisCancelled,
};
use actionlint_host_interfaces::{
    DirectoryEntry, EntryKindAfterFollowingLinks, FileSystem, FileSystemError, FileSystemFailure,
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing, InMemoryFileSystem,
    InMemoryRemoteRepositoryFiles, NativeFileSystem,
};
use actionlint_project_discovery::{
    DiscoveredProject, DiscoveryError, RequestedFileInProjectRoot, RequestedPathsInProjectRoot,
    discover_directory_selecting, discover_requested_paths,
};
use actionlint_project_model::{
    ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, Project,
    ReferenceUnavailability, UsesCaller, UsesResolution,
};
use actionlint_reference_resolution::{
    ResolutionError, resolve_references, resolve_references_in_discovered_project,
};

struct OutsideGit;

impl GitRepository for OutsideGit {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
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
    LocalWorkflowFileMissing,
    Unresolved,
}

fn resolutions(project: &Project) -> Vec<(String, Resolved)> {
    project
        .uses_sites()
        .into_iter()
        .map(|site| {
            let resolved = match project.uses_resolution(site.id) {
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
                Some(UsesResolution::LocalWorkflowFileMissing) => {
                    Resolved::LocalWorkflowFileMissing
                }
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

const WORKFLOW: &str = indoc! {r#"
    on: push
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
"#};

const COMPOSITE_MANIFEST: &str = indoc! {r#"
    name: setup
    runs:
      using: composite
      steps:
        - uses: ./actions/inner
          shell: bash
"#};

fn repository() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", WORKFLOW)
        .with_file(
            "repo/.github/workflows/reusable.yml",
            indoc! {r#"
                on: workflow_call
                jobs: {}
            "#},
        )
        .with_file(
            "repo/.github/workflows/action.yml",
            indoc! {r#"
            on: push
            jobs: {}
        "#},
        )
        .with_file("repo/actions/setup/action.yml", COMPOSITE_MANIFEST)
        .with_file(
            "repo/actions/inner/action.yaml",
            indoc! {r#"
                name: inner
                runs:
                  using: node24
                  main: index.js
            "#},
        )
        .with_file("repo/docker-only/Dockerfile", "FROM alpine\n")
}

const NAMED_WORKFLOW: &str = ".github/workflows/ci.yml";

fn discover_named_workflow(
    file_system: &dyn FileSystem,
    root: &Path,
) -> Result<DiscoveredProject, DiscoveryError> {
    discover_requested_paths(
        file_system,
        &OutsideGit,
        root,
        &RequestedPathsInProjectRoot {
            directories: Vec::new(),
            files: vec![RequestedFileInProjectRoot {
                location: root.join(NAMED_WORKFLOW),
                repository_path: NAMED_WORKFLOW.to_owned(),
            }],
        },
        &|_| true,
        &AnalysisCancellation::never_cancelled(),
    )
}

#[test]
fn a_discovered_repository_resolves_its_local_references() {
    let discovered =
        discover_directory_selecting(&repository(), &OutsideGit, Path::new("repo"), &|_| true)
            .unwrap();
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
                Resolved::LocalWorkflowFileMissing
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
                "./../outside",
                &ReferenceUnavailability::PathLeavesTheRepository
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
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let loaded: Vec<(String, DocumentKind, DocumentRole)> = project
        .documents()
        .iter()
        .map(|document| {
            (
                document.source().name().to_owned(),
                document.kind(),
                document.role(),
            )
        })
        .collect();
    assert_eq!(
        loaded,
        [
            (
                "repo/.github/workflows/ci.yml".to_owned(),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory
            ),
            (
                "repo/actions/setup/action.yml".to_owned(),
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName
            ),
            (
                "repo/.github/workflows/action.yml".to_owned(),
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName
            ),
            (
                "repo/.github/workflows/reusable.yml".to_owned(),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory
            ),
            (
                "repo/actions/inner/action.yaml".to_owned(),
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName
            ),
        ]
    );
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
                Resolved::LocalWorkflowFileMissing
            ),
        ]
    );
}

struct UnreadableManifests(InMemoryFileSystem);

impl FileSystem for UnreadableManifests {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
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

    fn working_directory(&self) -> Option<PathBuf> {
        self.0.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.0.path_with_symbolic_links_resolved(path)
    }
}

fn unavailable(project: &Project) -> Vec<(String, ReferenceUnavailability)> {
    project
        .unavailable_references()
        .iter()
        .map(|unavailable| (unavailable.reference.clone(), unavailable.reason.clone()))
        .collect()
}

#[test]
fn a_manifest_that_cannot_be_read_is_an_unreadable_local_file() {
    let file_system = repository();
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &UnreadableManifests(file_system),
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let unreadable = ReferenceUnavailability::LocalFileUnreadable {
        detail: "repo/actions/setup/action.yml: permission denied".to_owned(),
    };
    assert!(
        unavailable(&project).contains(&("./actions/setup".to_owned(), unreadable.clone())),
        "{:?}",
        unavailable(&project)
    );
    assert!(unavailable(&project).contains(&("$/actions/setup/".to_owned(), unreadable)));
}

struct FileSystemIgnoringCase(InMemoryFileSystem);

impl FileSystem for FileSystemIgnoringCase {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.0.entry_kind(&lowercase(path))
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.0.read_directory(&lowercase(path))
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        self.0.read_text_file(&lowercase(path))
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.0.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.0.path_with_symbolic_links_resolved(path)
    }
}

fn lowercase(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

#[test]
fn a_local_action_directory_in_another_case_resolves_on_no_host_file_system() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
              - uses: ./Actions/Setup
              - uses: ./actions/setup
    "#};
    let files = InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/actions/setup/action.yml", COMPOSITE_MANIFEST);
    let case_differs = (
        "./Actions/Setup".to_owned(),
        ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
            directory_in_repository: "actions/setup".to_owned(),
        },
    );
    let discovered = discover_named_workflow(&files, Path::new("repo")).unwrap();
    let project =
        resolve_references(discovered, &files, &InMemoryRemoteRepositoryFiles::new()).unwrap();
    let setup_references = |project: &Project| -> Vec<(String, ReferenceUnavailability)> {
        unavailable(project)
            .into_iter()
            .filter(|(reference, _)| reference.to_lowercase() == "./actions/setup")
            .collect()
    };
    assert_eq!(
        setup_references(&project),
        std::slice::from_ref(&case_differs)
    );
    let ignoring_case = FileSystemIgnoringCase(files);
    let discovered = discover_named_workflow(&ignoring_case, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &ignoring_case,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    assert_eq!(setup_references(&project), [case_differs]);
}

const PATH_SHAPES_WORKFLOW: &str = indoc! {r#"
    on: push
    jobs:
      action:
        runs-on: ubuntu-latest
        steps:
          - uses: $/
          - uses: $//
          - uses: ./
          - uses: ./actions
          - uses: ./file/action.yml
          - uses: ./file
          - uses: ./../outside
          - uses: ./latin1
      no-path:
        uses: $/
      only-slashes:
        uses: $//
      directory:
        uses: ./.github/workflows
      latin1-workflow:
        uses: ./latin1/action.yml
"#};

struct Latin1Files(InMemoryFileSystem);

impl FileSystem for Latin1Files {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.0.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.0.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        if path.starts_with("repo/latin1") {
            return Err(FileSystemError::new(path, FileSystemFailure::TextIsNotUtf8));
        }
        self.0.read_text_file(path)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.0.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.0.path_with_symbolic_links_resolved(path)
    }
}

/// The step cases follow an integration test of the Go implementation.
///
/// - [`self_repository_uses_invalid_path.out`][go-expectation]
///
/// [go-expectation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/testdata/err/self_repository_uses_invalid_path.out
#[test]
fn uses_paths_that_name_directories_files_or_nothing_never_stop_resolution() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", PATH_SHAPES_WORKFLOW)
        .with_file("repo/actions/setup/action.yml", "name: a\n")
        .with_file("repo/file", "not a directory\n")
        .with_file("repo/latin1/action.yml", "");
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &Latin1Files(file_system),
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let nothing = ReferenceUnavailability::NothingFoundAtReference;
    let not_utf8 = |path: &str| ReferenceUnavailability::LocalFileUnreadable {
        detail: format!("{path}: the file is not UTF-8 text"),
    };
    assert_eq!(
        unavailable(&project),
        [
            ("$/".to_owned(), nothing.clone()),
            ("$//".to_owned(), nothing.clone()),
            ("./".to_owned(), nothing.clone()),
            ("./actions".to_owned(), nothing.clone()),
            ("./file/action.yml".to_owned(), nothing.clone()),
            ("./file".to_owned(), nothing),
            (
                "./../outside".to_owned(),
                ReferenceUnavailability::PathLeavesTheRepository
            ),
            ("./latin1".to_owned(), not_utf8("repo/latin1/action.yml")),
            (
                "./latin1/action.yml".to_owned(),
                not_utf8("repo/latin1/action.yml")
            ),
        ]
    );
    assert!(
        resolutions(&project)
            .iter()
            .all(|(_, resolved)| *resolved == Resolved::Unresolved)
    );
}

#[cfg(unix)]
#[test]
fn native_paths_with_a_nul_or_a_symbolic_link_loop_never_stop_resolution() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("uses-path-shapes");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
    std::fs::create_dir_all(root.join("loop")).unwrap();
    std::os::unix::fs::symlink("action.yml", root.join("loop/action.yml")).unwrap();
    std::fs::write(
        root.join(".github/workflows/ci.yml"),
        indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - uses: "./nul\0name"
                  - uses: ./loop
        "#},
    )
    .unwrap();
    let discovered = discover_named_workflow(&NativeFileSystem, &root).unwrap();
    let project = resolve_references(
        discovered,
        &NativeFileSystem,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let reasons = unavailable(&project);
    assert_eq!(
        reasons[0],
        (
            "./nul\0name".to_owned(),
            ReferenceUnavailability::NothingFoundAtReference
        )
    );
    assert_eq!(reasons[1].0, "./loop");
    assert!(matches!(
        reasons[1].1,
        ReferenceUnavailability::LocalFileUnreadable { .. }
    ));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn resolution_errors_describe_their_cause() {
    assert_eq!(
        ResolutionError::Project {
            path: PathBuf::from("repo"),
            error: actionlint_project_model::ProjectBuilderError::TooManySources,
        }
        .to_string(),
        "repo: the project has more sources than u32 ids"
    );
}

#[test]
fn a_local_file_loaded_for_a_call_takes_the_role_its_path_gives() {
    let file_system = InMemoryFileSystem::new()
        .with_file(
            &format!("repo/{NAMED_WORKFLOW}"),
            indoc! {r#"
                on: push
                jobs:
                  inside:
                    uses: ./.github/workflows/called.yml
                  outside:
                    uses: ./workflows/elsewhere.yml
                  step:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./actions/setup
            "#},
        )
        .with_file(
            "repo/.github/workflows/called.yml",
            indoc! {r#"
                on: workflow_call
                jobs: {}
            "#},
        )
        .with_file(
            "repo/workflows/elsewhere.yml",
            indoc! {r#"
            on: workflow_call
            jobs: {}
        "#},
        )
        .with_file(
            "repo/actions/setup/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps: []
            "#},
        );
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let roles: Vec<(&str, DocumentRole)> = project
        .documents()
        .iter()
        .map(|document| (document.source().name(), document.role()))
        .collect();
    assert_eq!(
        roles,
        [
            (
                "repo/.github/workflows/ci.yml",
                DocumentRole::WorkflowInWorkflowsDirectory
            ),
            (
                "repo/actions/setup/action.yml",
                DocumentRole::ActionManifestByFileName
            ),
            (
                "repo/.github/workflows/called.yml",
                DocumentRole::WorkflowInWorkflowsDirectory
            ),
            (
                "repo/workflows/elsewhere.yml",
                DocumentRole::ReusableWorkflowReferencedByUses
            ),
        ]
    );
}

#[test]
fn a_cancellation_request_stops_resolution_before_the_next_uses_site() {
    let discovered =
        discover_directory_selecting(&repository(), &OutsideGit, Path::new("repo"), &|_| true)
            .unwrap();
    let requester = AnalysisCancellationRequester::new();
    requester.request_cancellation();
    let cancelled = ResolutionError::Cancelled(AnalysisCancelled);
    assert_eq!(
        resolve_references_in_discovered_project(
            discovered,
            &repository(),
            &InMemoryRemoteRepositoryFiles::new(),
            &requester.cancellation(),
        )
        .map(|_| ()),
        Err(cancelled.clone())
    );
    assert_eq!(
        cancelled.to_string(),
        "the analysis stopped on a cancellation request"
    );
}
