use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use actionlint_host_interfaces::{EntryKindAfterFollowingLinks, FileSystem, FileSystemError};

const GIT_ENTRY_NAME: &str = ".git";
const GITHUB_DIRECTORY_NAME: &str = ".github";
const CURRENT_DIRECTORY: &str = ".";
const PARENT_DIRECTORY: &str = "..";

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct LexicalPath {
    anchor: PathBuf,
    leading_parent_directories: usize,
    names: Vec<OsString>,
}

impl LexicalPath {
    fn of(path: &Path) -> Self {
        let mut lexical = Self {
            anchor: PathBuf::new(),
            leading_parent_directories: 0,
            names: Vec::new(),
        };
        for component in path.components() {
            match component {
                Component::Prefix(_) | Component::RootDir => {
                    lexical.anchor.push(component.as_os_str());
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    if lexical.names.pop().is_none() && lexical.anchor.as_os_str().is_empty() {
                        lexical.leading_parent_directories += 1;
                    }
                }
                Component::Normal(name) => lexical.names.push(name.to_os_string()),
            }
        }
        lexical
    }

    fn is_relative(&self) -> bool {
        self.anchor.as_os_str().is_empty()
    }

    fn to_path(&self) -> PathBuf {
        let mut path = self.anchor.clone();
        for _ in 0..self.leading_parent_directories {
            path.push(PARENT_DIRECTORY);
        }
        for name in &self.names {
            path.push(name);
        }
        if path.as_os_str().is_empty() {
            PathBuf::from(CURRENT_DIRECTORY)
        } else {
            path
        }
    }
}

pub fn lexically_normalized_path(path: &Path) -> PathBuf {
    LexicalPath::of(path).to_path()
}

/// The rule follows `FromDirectory` in the Go implementation.
///
/// - [`displaypath.go`, line 8][from-directory]
///
/// [from-directory]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/base/displaypath/displaypath.go#L8
pub fn display_path_from_working_directory(working_directory: &Path, path: &Path) -> PathBuf {
    let directory = LexicalPath::of(working_directory);
    let target = LexicalPath::of(path);
    if target.is_relative() || directory.anchor != target.anchor {
        return path.to_path_buf();
    }
    let shared = directory
        .names
        .iter()
        .zip(&target.names)
        .take_while(|(directory_name, target_name)| directory_name == target_name)
        .count();
    let relative = LexicalPath {
        anchor: PathBuf::new(),
        leading_parent_directories: directory.names.len() - shared,
        names: target.names[shared..].to_vec(),
    }
    .to_path();
    if path.as_os_str().len() < relative.as_os_str().len() {
        path.to_path_buf()
    } else {
        relative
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
