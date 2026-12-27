use std::ffi::OsString;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

pub const CURRENT_DIRECTORY: &str = ".";
const PARENT_DIRECTORY: &str = "..";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LexicalPath {
    anchor: PathBuf,
    pub(crate) leading_parent_directories: usize,
    pub(crate) names: Vec<OsString>,
}

impl LexicalPath {
    pub(crate) fn of(path: &Path) -> Self {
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

    pub(crate) fn is_relative(&self) -> bool {
        self.anchor.as_os_str().is_empty()
    }

    pub(crate) fn to_path(&self) -> PathBuf {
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

pub fn location_name(root: &Path, repository_path: &str) -> String {
    if root
        .components()
        .all(|component| component == Component::CurDir)
    {
        repository_path.to_owned()
    } else {
        root.join(repository_path).to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_names_omit_a_current_directory_root() {
        similar_asserts::assert_eq!(actual: location_name(Path::new("."), "action.yml"), expected: "action.yml");
        similar_asserts::assert_eq!(actual: location_name(Path::new(""), "action.yml"), expected: "action.yml");
        similar_asserts::assert_eq!(
            actual: location_name(Path::new("fixtures/repo"), ".github/workflows/ci.yml"),
            expected: "fixtures/repo/.github/workflows/ci.yml"
        );
    }
}
