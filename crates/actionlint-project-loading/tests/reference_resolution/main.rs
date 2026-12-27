use indoc::formatdoc;
use indoc::indoc;
mod anchored_uses_shared_by_a_step_and_a_job;
mod remote_references;

use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::FileSystemFailure;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_loading::loading::DiscoveredProject;
use actionlint_project_loading::loading::DiscoveryError;
use actionlint_project_loading::loading::RequestedFileInProjectRoot;
use actionlint_project_loading::loading::RequestedPathsInProjectRoot;
use actionlint_project_loading::loading::ResolutionError;
use actionlint_project_loading::loading::discover_directory_selecting;
use actionlint_project_loading::loading::discover_requested_paths;
use actionlint_project_loading::loading::locate_project_root;
use actionlint_project_loading::loading::resolve_references;
use actionlint_project_loading::loading::resolve_references_in_discovered_project;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_project_model::cancellation::AnalysisCancellationRequester;
use actionlint_project_model::cancellation::AnalysisCancelled;
use actionlint_workflow_documents::model::DocumentKind;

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
        &NoGitRepository,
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
        discover_directory_selecting(&repository(), &NoGitRepository, Path::new("repo"), &|_| {
            true
        })
        .unwrap();
    let project = resolve_references(
        discovered,
        &repository(),
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: resolutions(&project),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: unavailable(&project),
        expected: [
            (
                "./missing".to_owned(),
                ReferenceUnavailability::NothingFoundAtReference
            ),
            (
                "./../outside".to_owned(),
                ReferenceUnavailability::PathLeavesTheRepository
            ),
            (
                "actions/checkout@v4".to_owned(),
                ReferenceUnavailability::NothingFoundAtReference
            ),
            (
                "octo/repo/.github/workflows/w.yml@v1".to_owned(),
                ReferenceUnavailability::NothingFoundAtReference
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
    similar_asserts::assert_eq!(
        actual: loaded,
        expected: [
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
    similar_asserts::assert_eq!(
        actual: resolutions(&project)
            .into_iter()
            .filter(|(text, _)| text.starts_with("./.github/workflows/"))
            .collect::<Vec<_>>(),
        expected: [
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

struct ReadsFailingBelow {
    files: InMemoryFileSystem,
    failures: Vec<(&'static str, FileSystemFailure)>,
}

impl FileSystem for ReadsFailingBelow {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.files.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.files.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        match self
            .failures
            .iter()
            .find(|(directory, _)| path.starts_with(directory))
        {
            Some((_, failure)) => Err(FileSystemError::new(path, *failure)),
            None => self.files.read_text_file(path),
        }
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_text_file(path)
            .map(String::into_bytes)
            .map_err(io::Error::other)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.files.working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.files.path_with_symbolic_links_resolved(path)
    }
}

fn unreadable(path: &str, failure: FileSystemFailure) -> ReferenceUnavailability {
    ReferenceUnavailability::LocalFileUnreadable {
        detail: FileSystemError::new(Path::new(path), failure).to_string(),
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
    let files = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./actions/setup
                      - uses: $/actions/setup/
                      - uses: ./actions/other
            "#},
        )
        .with_file("repo/actions/setup/action.yml", "name: setup\n")
        .with_file("repo/actions/other/action.yml", "name: other\n");
    let discovered = discover_named_workflow(&files, Path::new("repo")).unwrap();
    let denied = FileSystemFailure::Io(io::ErrorKind::PermissionDenied);
    let project = resolve_references(
        discovered,
        &ReadsFailingBelow {
            files,
            failures: vec![("repo/actions/setup", denied)],
        },
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: unavailable(&project),
        expected: [
            (
                "./actions/setup".to_owned(),
                unreadable("repo/actions/setup/action.yml", denied)
            ),
            (
                "$/actions/setup/".to_owned(),
                unreadable("repo/actions/setup/action.yml", denied)
            ),
        ]
    );
}

#[test]
fn a_read_failure_that_means_no_file_leaves_nothing_at_the_reference() {
    let files = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./invalid-input
                      - uses: ./invalid-filename
                      - uses: ./busy
            "#},
        )
        .with_file("repo/invalid-input/action.yml", "name: a\n")
        .with_file("repo/invalid-filename/action.yml", "name: a\n")
        .with_file("repo/busy/action.yml", "name: a\n");
    let discovered = discover_named_workflow(&files, Path::new("repo")).unwrap();
    let busy = FileSystemFailure::Io(io::ErrorKind::ResourceBusy);
    let project = resolve_references(
        discovered,
        &ReadsFailingBelow {
            files,
            failures: vec![
                (
                    "repo/invalid-input",
                    FileSystemFailure::Io(io::ErrorKind::InvalidInput),
                ),
                (
                    "repo/invalid-filename",
                    FileSystemFailure::Io(io::ErrorKind::InvalidFilename),
                ),
                ("repo/busy", busy),
            ],
        },
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: unavailable(&project),
        expected: [
            (
                "./invalid-input".to_owned(),
                ReferenceUnavailability::NothingFoundAtReference
            ),
            (
                "./invalid-filename".to_owned(),
                ReferenceUnavailability::NothingFoundAtReference
            ),
            (
                "./busy".to_owned(),
                unreadable("repo/busy/action.yml", busy)
            ),
        ]
    );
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

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.read_file_bytes(&lowercase(path))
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
    similar_asserts::assert_eq!(
        actual: setup_references(&project),
        expected: std::slice::from_ref(&case_differs)
    );
    let ignoring_case = FileSystemIgnoringCase(files);
    let discovered = discover_named_workflow(&ignoring_case, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &ignoring_case,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: setup_references(&project), expected: [case_differs]);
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
        uses: ./.github/workflows/latin1.yml
"#};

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
        .with_file("repo/latin1/action.yml", "")
        .with_file("repo/.github/workflows/latin1.yml", "");
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &ReadsFailingBelow {
            files: file_system,
            failures: vec![
                ("repo/latin1", FileSystemFailure::TextIsNotUtf8),
                (
                    "repo/.github/workflows/latin1.yml",
                    FileSystemFailure::TextIsNotUtf8,
                ),
            ],
        },
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    let nothing = ReferenceUnavailability::NothingFoundAtReference;
    let not_utf8 = |path: &str| unreadable(path, FileSystemFailure::TextIsNotUtf8);
    similar_asserts::assert_eq!(
        actual: unavailable(&project),
        expected: [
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
                "./.github/workflows/latin1.yml".to_owned(),
                not_utf8("repo/.github/workflows/latin1.yml")
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolutions(&project)
            .into_iter()
            .filter(|(_, resolved)| *resolved != Resolved::Unresolved)
            .collect::<Vec<_>>(),
        expected: []
    );
}

#[test]
fn a_resolution_error_around_another_error_names_the_path_and_reads_as_that_error() {
    let too_many_sources = actionlint_project_model::ProjectBuilderError::TooManySources;
    similar_asserts::assert_eq!(
        actual: [
            ResolutionError::Project {
                path: PathBuf::from("repo"),
                error: too_many_sources.clone(),
            }
            .to_string(),
            ResolutionError::Cancelled(AnalysisCancelled).to_string(),
        ],
        expected: [
            format!("repo: {too_many_sources}"),
            AnalysisCancelled.to_string()
        ]
    );
}

#[test]
fn a_local_directory_with_a_lowercase_dockerfile_is_an_action() {
    let file_system = InMemoryFileSystem::new()
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./lower
            "#},
        )
        .with_file("repo/lower/dockerfile", "FROM alpine\n");
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: resolutions(&project),
        expected: [(
            "./lower".to_owned(),
            Resolved::Dockerfile {
                directory: "lower".to_owned(),
                dockerfile: "repo/lower/dockerfile".to_owned()
            }
        )]
    );
}

#[test]
fn a_reference_from_a_requested_subdirectory_resolves_against_the_located_root() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            "repo/.github/workflows/ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./actions/setup
                      - uses: $/actions/setup
            "#},
        )
        .with_file("repo/actions/setup/action.yml", "name: setup\n");
    let located = locate_project_root(&file_system, Path::new("repo/.github/workflows"), None)
        .unwrap()
        .unwrap();
    let discovered = discover_requested_paths(
        &file_system,
        &NoGitRepository,
        &located.root,
        &RequestedPathsInProjectRoot {
            directories: vec![located.searched_directory_inside_root],
            files: Vec::new(),
        },
        &|_| true,
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: resolutions(&project),
        expected: [
            (
                "./actions/setup".to_owned(),
                manifest("actions/setup", "repo/actions/setup/action.yml")
            ),
            (
                "$/actions/setup".to_owned(),
                manifest("actions/setup", "repo/actions/setup/action.yml")
            ),
        ]
    );
}

/// GitHub runs 49587866553 and 49590188473 rejected a workflow file with a local call of a file
/// outside `.github/workflows`.
#[test]
fn a_local_call_loads_a_file_with_the_role_of_its_path_and_no_file_outside_the_workflows_directory()
{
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
                  missing-outside:
                    uses: ./workflows/missing.yml
                  below:
                    uses: ./.github/workflows/nested/below.yml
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
            "repo/.github/workflows/nested/below.yml",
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
    similar_asserts::assert_eq!(
        actual: roles,
        expected: [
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
        ]
    );
    similar_asserts::assert_eq!(
        actual: resolutions(&project)
            .into_iter()
            .filter(|(uses, _)| uses.contains("workflows/"))
            .collect::<Vec<_>>(),
        expected: [
            (
                "./.github/workflows/called.yml".to_owned(),
                Resolved::ReusableWorkflow("repo/.github/workflows/called.yml".to_owned())
            ),
            ("./workflows/elsewhere.yml".to_owned(), Resolved::Unresolved),
            ("./workflows/missing.yml".to_owned(), Resolved::Unresolved),
            (
                "./.github/workflows/nested/below.yml".to_owned(),
                Resolved::Unresolved
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: unavailable(&project), expected: []);
    similar_asserts::assert_eq!(
        actual: project
            .workflows_reached_only_through_calls()
            .into_iter()
            .map(|workflow| project.document(workflow).unwrap().source().name())
            .collect::<Vec<_>>(),
        expected: ["repo/.github/workflows/called.yml"]
    );
}

#[test]
fn a_cancellation_request_stops_resolution_before_the_next_uses_site() {
    let file_system = InMemoryFileSystem::new().with_file(
        "repo/.github/workflows/ci.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/act@v1
        "#},
    );
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let remote = InMemoryRemoteRepositoryFiles::new();
    let requester = AnalysisCancellationRequester::new();
    requester.request_cancellation();
    similar_asserts::assert_eq!(
        actual: resolve_references_in_discovered_project(
            discovered,
            &file_system,
            &remote,
            &requester.cancellation(),
        )
        .map(|_| ()),
        expected: Err(ResolutionError::Cancelled(AnalysisCancelled))
    );
    similar_asserts::assert_eq!(actual: remote.resolutions(), expected: []);
}

fn resolution_of_src_local_after(checkout: &str) -> Vec<(String, Resolved)> {
    resolution_of_src_local_in(&formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - {checkout}
              - uses: ./src/local
    "#})
}

fn resolution_of_src_local_in(workflow: &str) -> Vec<(String, Resolved)> {
    let local = indoc! {r#"
        name: local
        runs:
          using: node24
          main: index.js
    "#};
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", workflow)
        .with_file("repo/local/action.yml", local)
        .with_file("repo/src/local/action.yml", local);
    let discovered = discover_named_workflow(&file_system, Path::new("repo")).unwrap();
    let project = resolve_references(
        discovered,
        &file_system,
        &InMemoryRemoteRepositoryFiles::new(),
    )
    .unwrap();
    resolutions(&project)
        .into_iter()
        .filter(|(text, _)| text.starts_with("./"))
        .collect()
}

/// `actions/checkout` receives an unquoted `3.10` as `3.1`.
#[test]
fn a_checkout_path_that_is_a_number_is_the_directory_that_the_action_receives() {
    let resolution_after = |path: &str, uses: &str| {
        resolution_of_src_local_in(
            &include_str!("fixtures/checkout-into-a-path-workflow.yml")
                .replace("DIRECTORY", path)
                .replace("LOCAL_ACTION", uses),
        )
    };
    let local_action = || manifest("local", "repo/local/action.yml");
    similar_asserts::assert_eq!(
        actual: [
            resolution_after("3.10", "./3.1/local"),
            resolution_after("3.10", "./3.10/local"),
            resolution_after("'3.10'", "./3.10/local"),
        ],
        expected: [
            [("./3.1/local".to_owned(), local_action())],
            [("./3.10/local".to_owned(), Resolved::Unresolved)],
            [("./3.10/local".to_owned(), local_action())],
        ]
    );
}

/// `actions/checkout` with `path: src` puts this repository into `src` of the workspace. After a
/// checkout into `other` alone, nothing is known to lie in `src`. After a checkout of another
/// repository or of a ref into `src`, `src` holds files of another revision.
#[test]
fn a_workspace_path_resolves_through_the_directory_of_the_checkout_of_this_repository_before_it() {
    let src_local = |resolved| vec![("./src/local".to_owned(), resolved)];
    similar_asserts::assert_eq!(
        actual: [
            "uses: actions/checkout@v6",
            "{uses: actions/checkout@v6, with: {path: src}}",
            "{uses: actions/checkout@v6, with: {path: ./src/}}",
            "{uses: actions/checkout@v6, with: {path: other}}",
            "{uses: actions/checkout@v6, with: {path: src, repository: octo/other}}",
            "{uses: actions/checkout@v6, with: {path: src, ref: v1}}",
            "{uses: actions/checkout@v6, with: {path: '${{ github.sha }}'}}",
            "{if: github.event_name == 'push', uses: actions/checkout@v6, with: {path: src}}",
        ]
        .map(resolution_of_src_local_after),
        expected: [
            src_local(manifest("src/local", "repo/src/local/action.yml")),
            src_local(manifest("local", "repo/local/action.yml")),
            src_local(manifest("local", "repo/local/action.yml")),
            src_local(Resolved::Unresolved),
            src_local(Resolved::Unresolved),
            src_local(Resolved::Unresolved),
            src_local(Resolved::Unresolved),
            src_local(Resolved::Unresolved),
        ]
    );
}

/// A checkout into another directory leaves a workspace path as the checkouts before it left it.
#[test]
fn a_workspace_path_resolves_through_the_latest_checkout_whose_directory_holds_it() {
    similar_asserts::assert_eq!(
        actual: resolution_of_src_local_in(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - {uses: actions/checkout@v6, with: {path: src}}
                  - {uses: actions/checkout@v6, with: {repository: octo/tools, path: vendor-tools}}
                  - uses: ./src/local
        "#}),
        expected: [("./src/local".to_owned(), manifest("local", "repo/local/action.yml"))]
    );
}

/// A checkout step under a constant-false `if` never runs, and the checkout before it decides
/// where this repository lies in the workspace.
#[test]
fn a_workspace_path_resolves_past_a_checkout_that_a_constant_false_condition_skips() {
    let src_local = |resolved| vec![("./src/local".to_owned(), resolved)];
    similar_asserts::assert_eq!(
        actual: [
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - {uses: actions/checkout@v6, with: {path: src}}
                      - {if: false, uses: actions/checkout@v6, with: {path: other}}
                      - uses: ./src/local
            "#},
            indoc! {r#"
                on: push
                jobs:
                  build:
                    if: false
                    runs-on: ubuntu-latest
                    steps:
                      - {uses: actions/checkout@v6, with: {path: src}}
                      - uses: ./src/local
            "#},
        ]
        .map(resolution_of_src_local_in),
        expected: [
            src_local(manifest("local", "repo/local/action.yml")),
            src_local(manifest("src/local", "repo/src/local/action.yml")),
        ]
    );
}

/// The children of a `parallel` group run at the same time, so the order in YAML does not say which
/// checkout into `src` finishes last.
#[test]
fn a_workspace_path_that_two_checkouts_of_one_parallel_group_hold_is_unresolved() {
    let src_local = |resolved| vec![("./src/local".to_owned(), resolved)];
    similar_asserts::assert_eq!(
        actual: [
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - parallel:
                          - {uses: actions/checkout@v6, with: {repository: octo/tools, path: src}}
                          - {uses: actions/checkout@v6, with: {path: src}}
                      - uses: ./src/local
            "#},
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - parallel:
                          - {uses: actions/checkout@v6, with: {repository: octo/tools, path: tools}}
                          - {uses: actions/checkout@v6, with: {path: src}}
                      - uses: ./src/local
            "#},
        ]
        .map(resolution_of_src_local_in),
        expected: [
            src_local(Resolved::Unresolved),
            src_local(manifest("local", "repo/local/action.yml")),
        ]
    );
}

/// A background checkout runs on until a `wait` for it, so a checkout after it can finish first.
#[test]
fn a_workspace_path_that_an_unwaited_background_checkout_also_holds_is_unresolved() {
    let src_local = |resolved| vec![("./src/local".to_owned(), resolved)];
    similar_asserts::assert_eq!(
        actual: [
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - id: tools
                        uses: actions/checkout@v6
                        background: true
                        with: {repository: octo/tools, path: src}
                      - {uses: actions/checkout@v6, with: {path: src}}
                      - uses: ./src/local
            "#},
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - id: tools
                        uses: actions/checkout@v6
                        background: true
                        with: {repository: octo/tools, path: src}
                      - wait: tools
                      - {uses: actions/checkout@v6, with: {path: src}}
                      - uses: ./src/local
            "#},
        ]
        .map(resolution_of_src_local_in),
        expected: [
            src_local(Resolved::Unresolved),
            src_local(manifest("local", "repo/local/action.yml")),
        ]
    );
}
