use indoc::indoc;
use std::path::{Path, PathBuf};

use actionlint::{
    CheckEnvironment, CheckError, CheckedProject, CommandLineSettings, ConfigurationChoice,
    InMemoryFileSystem, JsonReport, NetworkAccess, ProjectAnalysis, RemoteFileCachePolicy,
    RepositoryFileScope, check_paths_with_configuration, json_report,
};
use actionlint_host_interfaces::{
    CommittedFileLocation, GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing,
    RemoteFileContent, RemoteRepositoryFiles, RemoteRetrievalFailure, RemoteRevision,
    RevisionResolution,
};

use super::finding_differences::FindingPosition;
use super::recorded_go_findings::{
    ComparisonInputIdentifier, InputTexts, RecordedGoFindingsError, RecordedGoInput,
};

pub const RUST_CONFIGURATION_FILE_NAME: &str = "actionlint.yaml";
const GIT_ENTRY_NAME: &str = ".git";
const PROJECT_FIXTURES_DIRECTORY: &str = "/testdata/projects/";
const BOUNDED_INPUT_PREFIX: &str = "bounded/";
const PROJECT_WORKFLOW_DIRECTORY: &str = "/.github/workflows/";
const SINGLE_FILE_FIXTURE_DIRECTORIES: [&str; 3] =
    ["/testdata/ok", "/testdata/examples", "/testdata/err"];
const GITHUB_DIRECTORY_NAME: &str = ".github";
pub const RUST_CONFIGURATION_DISABLING_SHELLCHECK: &str = indoc! {r#"
        lint:
          rules:
            disable: [shellcheck]
    "#};
const CACHE_DIRECTORY: &str = "cache";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RustFindingsError {
    Check {
        input: ComparisonInputIdentifier,
        error: CheckError,
    },
    RuleDefects {
        input: ComparisonInputIdentifier,
        defects: usize,
    },
    DiagnosticWithoutPosition {
        input: ComparisonInputIdentifier,
        rule: String,
    },
}

struct WorkingTreeOutsideGit;

impl GitRepository for WorkingTreeOutsideGit {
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

struct OfflineWithEmptyCache;

impl RemoteRepositoryFiles for OfflineWithEmptyCache {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    }

    fn fetch_file(
        &self,
        _location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    }
}

fn offline_with_empty_cache(
    _policy: RemoteFileCachePolicy,
    _cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(OfflineWithEmptyCache)
}

pub fn rust_configuration_text(input_configuration: Option<&str>) -> String {
    input_configuration
        .unwrap_or(RUST_CONFIGURATION_DISABLING_SHELLCHECK)
        .to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustFinding {
    pub position: FindingPosition,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoTestProjectFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoTestProject {
    RepositoryDirectory {
        directory: String,
        files: Vec<GoTestProjectFile>,
    },
    InputAlone,
}

/// The Go fixture tests load `testdata/{ok,examples,err}` and `testdata/projects/<name>` as
/// project directories. A bounded fixture under `.github/workflows` of a directory is a project:
/// the recording writes a `.git` file into that directory, and Go takes the nearest directory
/// with a `.git` entry above a file as its project root.
///
/// - project root: [`project.go`, line 44][project-root]
/// - `testdata/ok`: [`fixtures_test.go`, line 105][ok]
/// - `testdata/examples` and `testdata/err`: [`fixtures_test.go`, line 210][examples-and-err]
/// - `testdata/projects/<name>`: [`fixtures_test.go`, line 320][projects]
///
/// [project-root]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/workspace/project.go#L44
/// [ok]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/fixtures_test.go#L105
/// [examples-and-err]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/fixtures_test.go#L210
/// [projects]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/fixtures_test.go#L320
fn go_test_project_directory(
    input: &ComparisonInputIdentifier,
) -> Option<(String, Option<&'static str>)> {
    let id = input.as_str();
    if id.starts_with(BOUNDED_INPUT_PREFIX)
        && let Some((project, _)) = id.split_once(PROJECT_WORKFLOW_DIRECTORY)
    {
        return Some((project.to_owned(), None));
    }
    if let Some((before, after)) = id.split_once(PROJECT_FIXTURES_DIRECTORY) {
        let (name, _) = after.split_once('/')?;
        return Some((format!("{before}{PROJECT_FIXTURES_DIRECTORY}{name}"), None));
    }
    let (directory, _) = id.rsplit_once('/')?;
    SINGLE_FILE_FIXTURE_DIRECTORIES
        .iter()
        .any(|fixtures| directory.ends_with(fixtures))
        .then(|| (directory.to_owned(), Some(GITHUB_DIRECTORY_NAME)))
}

pub fn go_test_project(
    repository_root: &Path,
    input: &RecordedGoInput,
) -> Result<GoTestProject, RecordedGoFindingsError> {
    let Some((directory, subdirectory)) = go_test_project_directory(&input.id) else {
        return Ok(GoTestProject::InputAlone);
    };
    let id_in_checkout = input
        .id
        .as_str()
        .strip_prefix(BOUNDED_INPUT_PREFIX)
        .unwrap_or(input.id.as_str());
    let Some(checkout) = input.source.strip_suffix(id_in_checkout) else {
        return Ok(GoTestProject::InputAlone);
    };
    let project_directory = repository_root.join(checkout).join(
        directory
            .strip_prefix(BOUNDED_INPUT_PREFIX)
            .unwrap_or(&directory),
    );
    let mut files = Vec::new();
    let mut pending = vec![match subdirectory {
        Some(subdirectory) => project_directory.join(subdirectory),
        None => project_directory.clone(),
    }];
    while let Some(next) = pending.pop() {
        let entries = std::fs::read_dir(&next).and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<Vec<PathBuf>, _>>()
        });
        let entries = match entries {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(RecordedGoFindingsError::UnreadableFile {
                    path: next,
                    error_kind: error.kind(),
                });
            }
        };
        for path in entries {
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|error| {
                RecordedGoFindingsError::UnreadableFile {
                    path: path.clone(),
                    error_kind: error.kind(),
                }
            })?;
            let relative = path
                .strip_prefix(&project_directory)
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            files.push(GoTestProjectFile {
                path: relative,
                text,
            });
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(GoTestProject::RepositoryDirectory { directory, files })
}

pub fn observe_rust_findings(
    input: &ComparisonInputIdentifier,
    texts: &InputTexts,
    project: &GoTestProject,
) -> Result<Vec<RustFinding>, RustFindingsError> {
    let input_file_name = input.input_file_name();
    let mut file_system = InMemoryFileSystem::new()
        .with_file(&input_file_name, texts.source.clone())
        .with_file(
            RUST_CONFIGURATION_FILE_NAME,
            rust_configuration_text(texts.configuration.as_deref()),
        );
    let repository_file_scope = match project {
        GoTestProject::RepositoryDirectory { directory, files } => {
            let root = ComparisonInputIdentifier::new(directory.clone()).input_file_name();
            file_system = file_system.with_file(&format!("{root}/{GIT_ENTRY_NAME}"), "");
            for file in files {
                let path = format!("{root}/{}", file.path);
                if path != input_file_name {
                    file_system = file_system.with_file(&path, file.text.clone());
                }
            }
            RepositoryFileScope::WholeRepository
        }
        GoTestProject::InputAlone => RepositoryFileScope::SuppliedFilesOnly,
    };
    let environment = CheckEnvironment {
        file_system: &file_system,
        git: &WorkingTreeOutsideGit,
        platform_cache_directory: Some(PathBuf::from(CACHE_DIRECTORY)),
        remote_files: &offline_with_empty_cache,
        plugins: actionlint::PluginSupport::ReportConfiguredPluginsAsUnavailable,
        repository_file_scope,
    };
    let command_line = CommandLineSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from(RUST_CONFIGURATION_FILE_NAME)),
        network_access: Some(NetworkAccess::Offline),
        cache_directory: Some(PathBuf::from(CACHE_DIRECTORY)),
        plugin_components: Vec::new(),
        remote_findings: None,
    };
    let checked = check_paths_with_configuration(
        &environment,
        &[PathBuf::from(&input_file_name)],
        &command_line,
    )
    .map_err(|error| RustFindingsError::Check {
        input: input.clone(),
        error,
    })?;
    let analyses: Vec<ProjectAnalysis<'_>> = checked.iter().map(CheckedProject::view).collect();
    let mut findings = rust_findings_of_report(
        input,
        json_report(
            &analyses,
            checked
                .iter()
                .map(|checked| checked.hidden_remote_findings)
                .sum(),
        ),
    )?;
    // The Go findings come from the input alone on standard input, per go_arguments in
    // go_findings.json.
    if let GoTestProject::RepositoryDirectory { directory, .. } = project {
        let other_project_files = format!(
            "{}/",
            ComparisonInputIdentifier::new(directory.clone()).input_file_name()
        );
        findings.retain(|finding| {
            !finding
                .position
                .file
                .as_ref()
                .is_some_and(|file| file.starts_with(&other_project_files))
        });
    }
    Ok(findings)
}

pub fn rust_findings_of_report(
    input: &ComparisonInputIdentifier,
    report: JsonReport,
) -> Result<Vec<RustFinding>, RustFindingsError> {
    let input_file_name = input.input_file_name();
    if !report.rule_defects.is_empty() {
        return Err(RustFindingsError::RuleDefects {
            input: input.clone(),
            defects: report.rule_defects.len(),
        });
    }
    report
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            let start = diagnostic.location.start.ok_or_else(|| {
                RustFindingsError::DiagnosticWithoutPosition {
                    input: input.clone(),
                    rule: diagnostic.rule.clone(),
                }
            })?;
            Ok(RustFinding {
                position: FindingPosition {
                    file: diagnostic
                        .location
                        .file
                        .filter(|file| *file != input_file_name),
                    line: start.line,
                    column: start.column,
                    rule: diagnostic.rule,
                },
                code: diagnostic.code,
                message: diagnostic.message,
            })
        })
        .collect()
}
