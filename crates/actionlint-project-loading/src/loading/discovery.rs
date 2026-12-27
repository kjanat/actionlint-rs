use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;

use actionlint_workflow_documents::model::DocumentKind;

use crate::host_ports::DirectoryEntryKind;
use crate::host_ports::EntryKindAfterFollowingLinks;
use crate::host_ports::FileSystem;
use crate::host_ports::FileSystemError;
use crate::host_ports::GitError;
use crate::host_ports::GitFileMode;
use crate::host_ports::GitRecordedMode;
use crate::host_ports::GitRepository;
use crate::host_ports::GitWorkingTreeListing;
use crate::host_ports::location_name;
use crate::loading::discovered_project::DiscoveredProject;
use crate::loading::discovered_project::SkippedRepositoryEntry;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilderError;
use actionlint_project_model::RepositoryFileMode;
use actionlint_project_model::RepositoryFileModes;
use actionlint_project_model::UnavailableRepositoryFileModes;
use actionlint_project_model::cancellation::AnalysisCancellation;
use actionlint_project_model::cancellation::AnalysisCancelled;
use actionlint_project_model::cancellation::CancellationCheckpoint;
use actionlint_project_model::classify_discovered_file;
use actionlint_project_model::classify_named_file;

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
        Some(EntryKindAfterFollowingLinks::Directory) => {}
        Some(EntryKindAfterFollowingLinks::File | EntryKindAfterFollowingLinks::Other) => {
            return Err(DiscoveryError::ExpectedDirectory(directory.to_path_buf()));
        }
        None => return Err(DiscoveryError::PathNotFound(directory.to_path_buf())),
    }
    let mut project = DiscoveredProject::new(directory);
    let listing = git.list_files(directory).map_err(DiscoveryError::Git)?;
    record_file_modes(&mut project, &listing);
    let (repository_paths, symbolic_links) = match listing {
        GitWorkingTreeListing::Listed(files) => {
            let symbolic_links: BTreeSet<String> = files
                .iter()
                .filter(|file| {
                    file.recorded_mode == GitRecordedMode::Tracked(GitFileMode::SymbolicLink)
                })
                .map(|file| file.path.clone())
                .collect();
            let paths: Vec<String> = files.into_iter().map(|file| file.path).collect();
            (paths, symbolic_links)
        }
        GitWorkingTreeListing::NotInsideWorkingTree | GitWorkingTreeListing::GitUnavailable => {
            let walked = walk_directory(file_system, directory)?;
            for path in walked.neither_file_nor_directory {
                if selects_repository_path(&path) && may_hold_a_document(&path) {
                    project.record_skipped_entry(SkippedRepositoryEntry::NeitherFileNorDirectory {
                        repository_path: path,
                    });
                }
            }
            for link in &walked.symbolic_links {
                project
                    .builder_mut()
                    .add_repository_file(link.clone(), RepositoryFileMode::SymbolicLink);
            }
            let mut paths: Vec<String> = walked
                .files
                .into_iter()
                .chain(walked.symbolic_links.iter().cloned())
                .collect();
            paths.sort();
            (paths, walked.symbolic_links)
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
        if symbolic_links.contains(&candidate.repository_path) {
            add_symbolic_link_candidate(file_system, &mut project, candidate)?;
        } else {
            add_candidate(file_system, &mut project, candidate, SkipWhenMissing::Yes)?;
        }
    }
    Ok(project)
}

fn add_symbolic_link_candidate(
    file_system: &dyn FileSystem,
    project: &mut DiscoveredProject,
    candidate: CandidateFile,
) -> Result<(), DiscoveryError> {
    match file_system.read_text_file(&candidate.location) {
        Ok(text) => project
            .add_document(
                &candidate.repository_path,
                candidate.name,
                text,
                candidate.kind,
                candidate.role,
            )
            .map(|_| ())
            .map_err(|error| DiscoveryError::Project {
                path: candidate.location,
                error,
            }),
        Err(error) => {
            project.record_skipped_entry(SkippedRepositoryEntry::UnreadableSymbolicLink {
                repository_path: candidate.repository_path,
                error,
            });
            Ok(())
        }
    }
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
        record_file_modes(
            &mut project,
            &git.list_files(root).map_err(DiscoveryError::Git)?,
        );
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
        Some(EntryKindAfterFollowingLinks::File) => {}
        Some(EntryKindAfterFollowingLinks::Directory | EntryKindAfterFollowingLinks::Other) => {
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

fn record_file_modes(project: &mut DiscoveredProject, listing: &GitWorkingTreeListing) {
    let files = match listing {
        GitWorkingTreeListing::Listed(files) => files,
        GitWorkingTreeListing::NotInsideWorkingTree => {
            project
                .builder_mut()
                .record_repository_file_modes(RepositoryFileModes::Unavailable(
                    UnavailableRepositoryFileModes::OutsideGitWorkingTree,
                ));
            return;
        }
        GitWorkingTreeListing::GitUnavailable => {
            project
                .builder_mut()
                .record_repository_file_modes(RepositoryFileModes::Unavailable(
                    UnavailableRepositoryFileModes::GitUnavailable,
                ));
            return;
        }
    };
    project
        .builder_mut()
        .record_repository_file_modes(RepositoryFileModes::RecordedByGit);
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

struct WalkedDirectory {
    files: Vec<String>,
    symbolic_links: BTreeSet<String>,
    neither_file_nor_directory: Vec<String>,
}

fn may_hold_a_document(repository_path: &str) -> bool {
    classify_discovered_file(repository_path).is_some()
        || repository_path == ".github"
        || repository_path == ".github/workflows"
}

fn walk_directory(
    file_system: &dyn FileSystem,
    root: &Path,
) -> Result<WalkedDirectory, DiscoveryError> {
    let mut files = Vec::new();
    let mut symbolic_links = BTreeSet::new();
    let mut neither_file_nor_directory = Vec::new();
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
                DirectoryEntryKind::File => files.push(relative),
                DirectoryEntryKind::Directory if entry.name != GIT_DIRECTORY_NAME => {
                    pending.push(relative);
                }
                DirectoryEntryKind::Directory => {}
                DirectoryEntryKind::SymbolicLink => {
                    symbolic_links.insert(relative);
                }
                DirectoryEntryKind::Other => neither_file_nor_directory.push(relative),
            }
        }
    }
    files.sort();
    neither_file_nor_directory.sort();
    Ok(WalkedDirectory {
        files,
        symbolic_links,
        neither_file_nor_directory,
    })
}
