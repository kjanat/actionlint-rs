use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint_analysis_cancellation::{
    AnalysisCancellation, AnalysisCancelled, CancellationCheckpoint,
};
use actionlint_host_interfaces::{
    FileSystem, FileSystemEntryKind, FileSystemError, GitError, GitFileMode, GitRecordedMode,
    GitRepository, GitWorkingTreeListing,
};
use actionlint_project_model::{
    DocumentKind, DocumentRole, ProjectBuilderError, RepositoryFileMode,
};

use crate::discovered_project::DiscoveredProject;
use crate::document_classification::{
    classify_discovered_file, classify_named_file, location_name,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryError {
    PathNotFound(PathBuf),
    ExpectedDirectory(PathBuf),
    ExpectedFile(PathBuf),
    PathIsNotUtf8(PathBuf),
    FileSystem(FileSystemError),
    Git(GitError),
    Project {
        path: PathBuf,
        error: ProjectBuilderError,
    },
    Cancelled(AnalysisCancelled),
}

impl fmt::Display for DiscoveryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PathNotFound(path) => {
                write!(formatter, "{}: no such file or directory", path.display())
            }
            Self::ExpectedDirectory(path) => {
                write!(formatter, "{}: not a directory", path.display())
            }
            Self::ExpectedFile(path) => write!(formatter, "{}: not a file", path.display()),
            Self::PathIsNotUtf8(path) => {
                write!(formatter, "{}: the path is not UTF-8", path.display())
            }
            Self::FileSystem(error) => error.fmt(formatter),
            Self::Git(error) => error.fmt(formatter),
            Self::Project { path, error } => write!(formatter, "{}: {error}", path.display()),
            Self::Cancelled(cancelled) => cancelled.fmt(formatter),
        }
    }
}

impl Error for DiscoveryError {}

struct CandidateFile {
    repository_path: String,
    name: String,
    location: PathBuf,
    kind: DocumentKind,
    role: DocumentRole,
}

pub fn discover_directory_selecting(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    directory: &Path,
    selects_repository_path: &dyn Fn(&str) -> bool,
) -> Result<DiscoveredProject, DiscoveryError> {
    discover_directory_until_cancelled(
        file_system,
        git,
        directory,
        selects_repository_path,
        &AnalysisCancellation::never_cancelled(),
    )
}

fn discover_directory_until_cancelled(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    directory: &Path,
    selects_repository_path: &dyn Fn(&str) -> bool,
    cancellation: &AnalysisCancellation,
) -> Result<DiscoveredProject, DiscoveryError> {
    match file_system
        .entry_kind(directory)
        .map_err(DiscoveryError::FileSystem)?
    {
        Some(FileSystemEntryKind::Directory) => {}
        Some(FileSystemEntryKind::File | FileSystemEntryKind::Other) => {
            return Err(DiscoveryError::ExpectedDirectory(directory.to_path_buf()));
        }
        None => return Err(DiscoveryError::PathNotFound(directory.to_path_buf())),
    }
    let mut project = DiscoveredProject::new(directory);
    let repository_paths = match git.list_files(directory).map_err(DiscoveryError::Git)? {
        GitWorkingTreeListing::Listed(files) => {
            record_file_modes(&mut project, &files);
            files.into_iter().map(|file| file.path).collect()
        }
        GitWorkingTreeListing::NotInsideWorkingTree | GitWorkingTreeListing::GitUnavailable => {
            walk_directory(file_system, directory)?
        }
    };
    let candidates = repository_paths.into_iter().filter_map(|repository_path| {
        if !selects_repository_path(&repository_path) {
            return None;
        }
        let (kind, role) = classify_discovered_file(&repository_path)?;
        Some(CandidateFile {
            name: location_name(directory, &repository_path),
            location: directory.join(&repository_path),
            repository_path,
            kind,
            role,
        })
    });
    for candidate in candidates {
        stop_when_cancelled(cancellation)?;
        add_candidate(file_system, &mut project, candidate, SkipWhenMissing::Yes)?;
    }
    Ok(project)
}

fn stop_when_cancelled(cancellation: &AnalysisCancellation) -> Result<(), DiscoveryError> {
    cancellation
        .stop_when_requested()
        .map_err(DiscoveryError::Cancelled)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedFileInProjectRoot {
    pub location: PathBuf,
    pub repository_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RequestedPathsInProjectRoot {
    pub directories: Vec<String>,
    pub files: Vec<RequestedFileInProjectRoot>,
}

impl RequestedPathsInProjectRoot {
    pub fn directory_contains(&self, repository_path: &str) -> bool {
        self.directories.iter().any(|directory| {
            directory.is_empty()
                || repository_path
                    .strip_prefix(directory.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }
}

pub fn discover_requested_paths(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    root: &Path,
    requested: &RequestedPathsInProjectRoot,
    selects_repository_path: &dyn Fn(&str) -> bool,
    cancellation: &AnalysisCancellation,
) -> Result<DiscoveredProject, DiscoveryError> {
    stop_when_cancelled(cancellation)?;
    let mut project = if requested.directories.is_empty() {
        let mut project = DiscoveredProject::new(root);
        if let GitWorkingTreeListing::Listed(listed) =
            git.list_files(root).map_err(DiscoveryError::Git)?
        {
            record_file_modes(&mut project, &listed);
        }
        project
    } else {
        discover_directory_until_cancelled(
            file_system,
            git,
            root,
            &|repository_path| {
                requested.directory_contains(repository_path)
                    && selects_repository_path(repository_path)
            },
            cancellation,
        )?
    };
    for file in &requested.files {
        stop_when_cancelled(cancellation)?;
        add_named_file(
            file_system,
            &mut project,
            &file.location,
            file.repository_path.clone(),
            location_name(root, &file.repository_path),
        )?;
    }
    Ok(project)
}

fn add_named_file(
    file_system: &dyn FileSystem,
    project: &mut DiscoveredProject,
    location: &Path,
    repository_path: String,
    name: String,
) -> Result<(), DiscoveryError> {
    match file_system
        .entry_kind(location)
        .map_err(DiscoveryError::FileSystem)?
    {
        Some(FileSystemEntryKind::File) => {}
        Some(FileSystemEntryKind::Directory | FileSystemEntryKind::Other) => {
            return Err(DiscoveryError::ExpectedFile(location.to_path_buf()));
        }
        None => return Err(DiscoveryError::PathNotFound(location.to_path_buf())),
    }
    if project.document_at(&repository_path).is_some() {
        return Ok(());
    }
    let (kind, role) = classify_named_file(&repository_path);
    let candidate = CandidateFile {
        name,
        location: location.to_path_buf(),
        repository_path,
        kind,
        role,
    };
    add_candidate(file_system, project, candidate, SkipWhenMissing::No)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkipWhenMissing {
    Yes,
    No,
}

fn add_candidate(
    file_system: &dyn FileSystem,
    project: &mut DiscoveredProject,
    candidate: CandidateFile,
    skip_when_missing: SkipWhenMissing,
) -> Result<(), DiscoveryError> {
    let text = match file_system.read_text_file(&candidate.location) {
        Ok(text) => text,
        Err(error) if error.is_not_found() && skip_when_missing == SkipWhenMissing::Yes => {
            return Ok(());
        }
        Err(error) => return Err(DiscoveryError::FileSystem(error)),
    };
    project
        .add_document(
            &candidate.repository_path,
            candidate.name,
            text,
            candidate.kind,
            candidate.role,
        )
        .map_err(|error| DiscoveryError::Project {
            path: candidate.location,
            error,
        })?;
    Ok(())
}

fn record_file_modes(
    project: &mut DiscoveredProject,
    files: &[actionlint_host_interfaces::GitListedFile],
) {
    for file in files {
        if let GitRecordedMode::Tracked(mode) = file.recorded_mode {
            let mode = match mode {
                GitFileMode::RegularFile => RepositoryFileMode::NonExecutableFile,
                GitFileMode::ExecutableFile => RepositoryFileMode::ExecutableFile,
                GitFileMode::SymbolicLink => RepositoryFileMode::SymbolicLink,
                GitFileMode::Submodule => RepositoryFileMode::Submodule,
            };
            project
                .builder_mut()
                .add_repository_file(file.path.clone(), mode);
        }
    }
}

const GIT_DIRECTORY_NAME: &str = ".git";

fn walk_directory(
    file_system: &dyn FileSystem,
    root: &Path,
) -> Result<Vec<String>, DiscoveryError> {
    let mut files = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(relative_directory) = pending.pop() {
        let location = root.join(&relative_directory);
        let entries = file_system
            .read_directory(&location)
            .map_err(DiscoveryError::FileSystem)?;
        for entry in entries {
            let relative = if relative_directory.is_empty() {
                entry.name.clone()
            } else {
                format!("{relative_directory}/{}", entry.name)
            };
            match entry.kind {
                FileSystemEntryKind::File => files.push(relative),
                FileSystemEntryKind::Directory if entry.name != GIT_DIRECTORY_NAME => {
                    pending.push(relative);
                }
                FileSystemEntryKind::Directory | FileSystemEntryKind::Other => {}
            }
        }
    }
    files.sort();
    Ok(files)
}
