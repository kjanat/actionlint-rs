use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint_diagnostic::Completeness;
use actionlint_host_interfaces::{
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing, InMemoryFileSystem,
    RemoteRepositoryFiles,
};
use actionlint_project_discovery::classify_discovered_file;
use actionlint_project_model::RepositoryFileScope;
use actionlint_reference_resolution::RemoteFileCachePolicy;

use crate::check::{CheckError, CheckedProject, PluginSupport};
use actionlint_github_runner_compatibility::CalendarDate;

use crate::configured_check::{
    CheckEnvironment, CommandLineSettings, ConfigurationChoice, RunnerHostInputs,
    check_paths_with_configuration,
};

const IN_MEMORY_CACHE_DIRECTORY: &str = "in-memory-cache";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InMemoryFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InMemoryFilePathProblem {
    Empty,
    StartsAtTheFileSystemRoot,
    HasAnEmptySegment,
    HasADotSegment,
    HasABackslash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InMemoryCheckError {
    InvalidFilePath {
        path: String,
        problem: InMemoryFilePathProblem,
    },
    DuplicateFilePath(String),
    Check(CheckError),
}

impl fmt::Display for InMemoryCheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFilePath { path, problem } => {
                let problem = match problem {
                    InMemoryFilePathProblem::Empty => "the path is empty",
                    InMemoryFilePathProblem::StartsAtTheFileSystemRoot => {
                        "the path starts with \"/\""
                    }
                    InMemoryFilePathProblem::HasAnEmptySegment => "the path holds an empty segment",
                    InMemoryFilePathProblem::HasADotSegment => {
                        "the path holds a \".\" or \"..\" segment"
                    }
                    InMemoryFilePathProblem::HasABackslash => "the path holds \"\\\"",
                };
                write!(formatter, "file path {path:?} is invalid: {problem}")
            }
            Self::DuplicateFilePath(path) => write!(formatter, "file path {path:?} is given twice"),
            Self::Check(error) => error.fmt(formatter),
        }
    }
}

impl InMemoryCheckError {
    pub fn help(&self) -> Option<&'static str> {
        match self {
            Self::InvalidFilePath {
                problem: InMemoryFilePathProblem::StartsAtTheFileSystemRoot,
                ..
            } => Some("give a path relative to the repository root"),
            Self::InvalidFilePath {
                problem: InMemoryFilePathProblem::HasABackslash,
                ..
            } => Some("separate segments with \"/\""),
            Self::InvalidFilePath {
                problem:
                    InMemoryFilePathProblem::Empty
                    | InMemoryFilePathProblem::HasAnEmptySegment
                    | InMemoryFilePathProblem::HasADotSegment,
                ..
            }
            | Self::DuplicateFilePath(_) => None,
            Self::Check(error) => error.help(),
        }
    }
}

impl Error for InMemoryCheckError {}

struct NoGitRepository;

impl GitRepository for NoGitRepository {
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

fn path_problem(path: &str) -> Option<InMemoryFilePathProblem> {
    if path.is_empty() {
        Some(InMemoryFilePathProblem::Empty)
    } else if path.starts_with('/') {
        Some(InMemoryFilePathProblem::StartsAtTheFileSystemRoot)
    } else if path.contains('\\') {
        Some(InMemoryFilePathProblem::HasABackslash)
    } else if path.split('/').any(str::is_empty) {
        Some(InMemoryFilePathProblem::HasAnEmptySegment)
    } else {
        path.split('/')
            .any(|segment| segment == "." || segment == "..")
            .then_some(InMemoryFilePathProblem::HasADotSegment)
    }
}

pub fn check_in_memory_files(
    files: &[InMemoryFile],
    configuration: Option<&InMemoryFile>,
    remote_files: &dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
) -> Result<Vec<CheckedProject>, InMemoryCheckError> {
    check_in_memory_files_assessed_on(files, configuration, remote_files, None)
}

/// The host passes the date of its clock as `assessment_date`, which runner-support and
/// runtime-lifecycle need to report.
pub fn check_in_memory_files_assessed_on(
    files: &[InMemoryFile],
    configuration: Option<&InMemoryFile>,
    remote_files: &dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>,
    assessment_date: Option<CalendarDate>,
) -> Result<Vec<CheckedProject>, InMemoryCheckError> {
    let mut seen = BTreeSet::new();
    let mut file_system = InMemoryFileSystem::new();
    for file in files.iter().chain(configuration) {
        if let Some(problem) = path_problem(&file.path) {
            return Err(InMemoryCheckError::InvalidFilePath {
                path: file.path.clone(),
                problem,
            });
        }
        if !seen.insert(file.path.as_str()) {
            return Err(InMemoryCheckError::DuplicateFilePath(file.path.clone()));
        }
        file_system = file_system.with_file(&file.path, file.text.clone());
    }
    if files.is_empty() && configuration.is_none() {
        return Ok(Vec::new());
    }
    let environment = CheckEnvironment {
        file_system: &file_system,
        git: &NoGitRepository,
        platform_cache_directory: Some(PathBuf::from(IN_MEMORY_CACHE_DIRECTORY)),
        remote_files,
        plugins: PluginSupport::ReportConfiguredPluginsAsUnavailable,
        repository_file_scope: RepositoryFileScope::SuppliedFilesOnly,
    };
    let command_line = CommandLineSettings {
        configuration: match configuration {
            Some(file) => ConfigurationChoice::UseFile(PathBuf::from(&file.path)),
            None => ConfigurationChoice::NoConfiguration,
        },
        runner_host_inputs: RunnerHostInputs {
            assessment_date,
            ..RunnerHostInputs::default()
        },
        ..CommandLineSettings::default()
    };
    let mut checked = check_paths_with_configuration(&environment, &[], &command_line)
        .map_err(InMemoryCheckError::Check)?;
    let skipped = files
        .iter()
        .filter(|file| {
            YAML_EXTENSIONS
                .iter()
                .any(|extension| file.path.ends_with(extension))
                && classify_discovered_file(&file.path).is_none()
        })
        .map(|file| {
            Completeness::incomplete(format!(
                "file \"{}\" is neither a workflow in .github/workflows nor an action manifest, and the check skipped it",
                file.path
            ))
        });
    if let [project] = checked.as_mut_slice() {
        project.analysis.completeness = skipped.fold(
            std::mem::take(&mut project.analysis.completeness),
            Completeness::combined_with,
        );
    }
    Ok(checked)
}

const YAML_EXTENSIONS: [&str; 2] = [".yml", ".yaml"];
