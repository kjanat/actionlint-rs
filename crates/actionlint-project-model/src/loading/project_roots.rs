use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;

use crate::host_ports::EntryKindAfterFollowingLinks;
use crate::host_ports::FileSystem;
use crate::host_ports::FileSystemError;
use crate::host_ports::LexicalPath;

const GIT_ENTRY_NAME: &str = ".git";
const GITHUB_DIRECTORY_NAME: &str = ".github";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedProjectRoot {
    pub root: PathBuf,
    pub searched_directory_inside_root: String,
}

impl LocatedProjectRoot {
    pub fn repository_path_of_entry(&self, entry_name: &str) -> String {
        if self.searched_directory_inside_root.is_empty() {
            entry_name.to_owned()
        } else {
            format!("{}/{entry_name}", self.searched_directory_inside_root)
        }
    }
}

struct RootCandidate {
    directory: PathBuf,
    searched_directory_inside_root: Vec<OsString>,
}

fn root_candidates(directory: &Path, current_directory: Option<&Path>) -> Vec<RootCandidate> {
    let current_directory_names: Vec<OsString> = current_directory
        .filter(|directory| directory.is_absolute())
        .map(|directory| LexicalPath::of(directory).names)
        .unwrap_or_default();
    let depth = current_directory_names.len();
    let mut lexical = LexicalPath::of(directory);
    let mut inside = Vec::new();
    let mut candidates = Vec::new();
    loop {
        candidates.push(RootCandidate {
            directory: lexical.to_path(),
            searched_directory_inside_root: inside.clone(),
        });
        if let Some(name) = lexical.names.pop() {
            inside.insert(0, name);
            continue;
        }
        let name_left_behind = depth
            .checked_sub(lexical.leading_parent_directories + 1)
            .and_then(|index| current_directory_names.get(index))
            .filter(|_| lexical.is_relative());
        let Some(name) = name_left_behind else {
            break;
        };
        inside.insert(0, name.clone());
        lexical.leading_parent_directories += 1;
    }
    candidates
}

fn joined_with_slashes(names: &[OsString]) -> String {
    names
        .iter()
        .map(|name| name.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// The Go implementation marks a root by a `.git` entry alone.
///
/// - [`project.go`, line 28][project-root]
///
/// [project-root]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/workspace/project.go#L28
pub fn locate_project_root(
    file_system: &dyn FileSystem,
    directory: &Path,
    current_directory: Option<&Path>,
) -> Result<Option<LocatedProjectRoot>, FileSystemError> {
    for candidate in root_candidates(directory, current_directory) {
        let holds_git_entry = file_system
            .entry_kind(&candidate.directory.join(GIT_ENTRY_NAME))?
            .is_some();
        if holds_git_entry
            || file_system.entry_kind(&candidate.directory.join(GITHUB_DIRECTORY_NAME))?
                == Some(EntryKindAfterFollowingLinks::Directory)
        {
            return Ok(Some(LocatedProjectRoot {
                root: candidate.directory,
                searched_directory_inside_root: joined_with_slashes(
                    &candidate.searched_directory_inside_root,
                ),
            }));
        }
    }
    Ok(None)
}
