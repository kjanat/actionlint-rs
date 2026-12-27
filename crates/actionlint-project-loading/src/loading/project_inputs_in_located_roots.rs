use std::path::Path;
use std::path::PathBuf;

use crate::host_ports::CURRENT_DIRECTORY;
use crate::host_ports::EntryKindAfterFollowingLinks;
use crate::host_ports::FileSystem;
use crate::host_ports::display_path_from_working_directory;
use crate::host_ports::lexically_normalized_path;
use crate::host_ports::location_name;
use crate::loading::discovery::DiscoveryError;
use crate::loading::discovery::RequestedFileInProjectRoot;
use crate::loading::discovery::RequestedPathsInProjectRoot;
use crate::loading::project_roots::LocatedProjectRoot;
use crate::loading::project_roots::locate_project_root;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInput {
    pub root: PathBuf,
    pub requested: RequestedPathsInProjectRoot,
}

fn entry_kind_of_input(
    file_system: &dyn FileSystem,
    path: &Path,
    spelled_path: &Path,
) -> Result<EntryKindAfterFollowingLinks, DiscoveryError> {
    file_system
        .entry_kind(path)
        .map_err(DiscoveryError::FileSystem)?
        .ok_or_else(|| DiscoveryError::PathNotFound(spelled_path.to_path_buf()))
}

fn file_name_of_input<'path>(
    path: &'path Path,
    spelled_path: &Path,
) -> Result<&'path str, DiscoveryError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| DiscoveryError::PathIsNotUtf8(spelled_path.to_path_buf()))
}

struct ProjectInputWithRootIdentity {
    root_with_symbolic_links_resolved: PathBuf,
    input: ProjectInput,
}

fn input_path_in_working_directory(working_directory: Option<&Path>, path: &Path) -> PathBuf {
    match working_directory {
        Some(directory) => lexically_normalized_path(&directory.join(path)),
        None => lexically_normalized_path(path),
    }
}

fn displayed_root(working_directory: Option<&Path>, root: &Path) -> PathBuf {
    match working_directory {
        Some(directory) => display_path_from_working_directory(directory, root),
        None => root.to_path_buf(),
    }
}

pub fn project_inputs_in_located_roots(
    file_system: &dyn FileSystem,
    paths: &[PathBuf],
) -> Result<Vec<ProjectInput>, DiscoveryError> {
    let working_directory = file_system.working_directory();
    let working_directory = working_directory.as_deref();
    let current_directory_input = [PathBuf::from(CURRENT_DIRECTORY)];
    let paths = if paths.is_empty() {
        &current_directory_input[..]
    } else {
        paths
    };
    let mut roots: Vec<ProjectInputWithRootIdentity> = Vec::new();
    for spelled_path in paths {
        let path = input_path_in_working_directory(working_directory, spelled_path);
        let is_directory = entry_kind_of_input(file_system, &path, spelled_path)?
            == EntryKindAfterFollowingLinks::Directory;
        let searched_directory = if is_directory {
            path.as_path()
        } else {
            path.parent().unwrap_or(Path::new(CURRENT_DIRECTORY))
        };
        let located = locate_project_root(file_system, searched_directory, working_directory)
            .map_err(DiscoveryError::FileSystem)?;
        let located = located.unwrap_or_else(|| LocatedProjectRoot {
            root: lexically_normalized_path(searched_directory),
            searched_directory_inside_root: String::new(),
        });
        let root_with_symbolic_links_resolved = file_system
            .path_with_symbolic_links_resolved(&located.root)
            .map_err(DiscoveryError::FileSystem)?;
        let index = match roots.iter().position(|known| {
            known.root_with_symbolic_links_resolved == root_with_symbolic_links_resolved
        }) {
            Some(index) => index,
            None => {
                roots.push(ProjectInputWithRootIdentity {
                    root_with_symbolic_links_resolved,
                    input: ProjectInput {
                        root: displayed_root(working_directory, &located.root),
                        requested: RequestedPathsInProjectRoot::default(),
                    },
                });
                roots.len() - 1
            }
        };
        let input = &mut roots[index].input;
        if is_directory {
            input
                .requested
                .directories
                .push(located.searched_directory_inside_root);
        } else {
            let repository_path =
                located.repository_path_of_entry(file_name_of_input(&path, spelled_path)?);
            input.requested.files.push(RequestedFileInProjectRoot {
                location: PathBuf::from(location_name(&input.root, &repository_path)),
                repository_path,
            });
        }
    }
    Ok(roots.into_iter().map(|root| root.input).collect())
}
