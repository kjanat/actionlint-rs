use std::error::Error;
use std::fmt;
use std::path::{Component, Path, PathBuf};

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

pub fn discover_directory(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    directory: &Path,
) -> Result<DiscoveredProject, DiscoveryError> {
    discover_directory_selecting(file_system, git, directory, &|_| true)
}

pub fn discover_directory_selecting(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    directory: &Path,
    selects_repository_path: &dyn Fn(&str) -> bool,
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
        add_candidate(file_system, &mut project, candidate, SkipWhenMissing::Yes)?;
    }
    Ok(project)
}

pub fn discover_files(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    root: &Path,
    files: &[PathBuf],
) -> Result<DiscoveredProject, DiscoveryError> {
    let mut project = DiscoveredProject::new(root);
    if let GitWorkingTreeListing::Listed(listed) =
        git.list_files(root).map_err(DiscoveryError::Git)?
    {
        record_file_modes(&mut project, &listed);
    }
    for file in files {
        let name = file
            .to_str()
            .ok_or_else(|| DiscoveryError::PathIsNotUtf8(file.clone()))?;
        match file_system
            .entry_kind(file)
            .map_err(DiscoveryError::FileSystem)?
        {
            Some(FileSystemEntryKind::File) => {}
            Some(FileSystemEntryKind::Directory | FileSystemEntryKind::Other) => {
                return Err(DiscoveryError::ExpectedFile(file.clone()));
            }
            None => return Err(DiscoveryError::PathNotFound(file.clone())),
        }
        let repository_path = repository_path_of(root, file);
        if project.document_at(&repository_path).is_some() {
            continue;
        }
        let (kind, role) = classify_named_file(&repository_path);
        let candidate = CandidateFile {
            name: name.to_owned(),
            location: file.clone(),
            repository_path,
            kind,
            role,
        };
        add_candidate(file_system, &mut project, candidate, SkipWhenMissing::No)?;
    }
    Ok(project)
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

fn without_current_directory(path: &Path) -> PathBuf {
    path.components()
        .filter(|component| *component != Component::CurDir)
        .collect()
}

fn repository_path_of(root: &Path, file: &Path) -> String {
    let root = without_current_directory(root);
    let file = without_current_directory(file);
    file.strip_prefix(&root)
        .unwrap_or(&file)
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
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
