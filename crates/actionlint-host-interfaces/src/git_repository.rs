use std::error::Error;
use std::fmt;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitFileMode {
    RegularFile,
    ExecutableFile,
    SymbolicLink,
    Submodule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitRecordedMode {
    Tracked(GitFileMode),
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitListedFile {
    pub path: String,
    pub recorded_mode: GitRecordedMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitWorkingTreeListing {
    Listed(Vec<GitListedFile>),
    NotInsideWorkingTree,
    GitUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    CouldNotStart(io::ErrorKind),
    CommandFailed {
        arguments: Vec<String>,
        exit_status: Option<i32>,
        standard_error: String,
    },
    OutputIsNotUtf8,
    UnrecognizedIndexEntry(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CouldNotStart(kind) => write!(formatter, "git could not start: {kind}"),
            Self::CommandFailed {
                arguments,
                exit_status,
                standard_error,
            } => {
                write!(formatter, "git {} failed", arguments.join(" "))?;
                if let Some(status) = exit_status {
                    write!(formatter, " with exit status {status}")?;
                }
                let standard_error = standard_error.trim();
                if !standard_error.is_empty() {
                    write!(formatter, ": {standard_error}")?;
                }
                Ok(())
            }
            Self::OutputIsNotUtf8 => formatter.write_str("git printed a path that is not UTF-8"),
            Self::UnrecognizedIndexEntry(entry) => {
                write!(
                    formatter,
                    "git printed an unrecognized index entry {entry:?}"
                )
            }
        }
    }
}

impl Error for GitError {}

pub trait GitRepository {
    fn list_files(&self, directory: &Path) -> Result<GitWorkingTreeListing, GitError>;
}

pub(crate) fn parse_staged_files(output: &str) -> Result<Vec<GitListedFile>, GitError> {
    let mut files: Vec<GitListedFile> = Vec::new();
    for entry in output.split('\0').filter(|entry| !entry.is_empty()) {
        let unrecognized = || GitError::UnrecognizedIndexEntry(entry.to_owned());
        let (metadata, path) = entry.split_once('\t').ok_or_else(unrecognized)?;
        let mode = match metadata.split(' ').next() {
            Some("100644") => GitFileMode::RegularFile,
            Some("100755") => GitFileMode::ExecutableFile,
            Some("120000") => GitFileMode::SymbolicLink,
            Some("160000") => GitFileMode::Submodule,
            Some(_) | None => return Err(unrecognized()),
        };
        if files.last().is_some_and(|last| last.path == path) {
            continue;
        }
        files.push(GitListedFile {
            path: path.to_owned(),
            recorded_mode: GitRecordedMode::Tracked(mode),
        });
    }
    Ok(files)
}

pub(crate) fn parse_untracked_files(output: &str) -> Vec<GitListedFile> {
    output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(|path| GitListedFile {
            path: path.to_owned(),
            recorded_mode: GitRecordedMode::Untracked,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracked(path: &str, mode: GitFileMode) -> GitListedFile {
        GitListedFile {
            path: path.to_owned(),
            recorded_mode: GitRecordedMode::Tracked(mode),
        }
    }

    #[test]
    fn staged_entries_map_each_git_mode() {
        let output = "100644 aaaa 0\tREADME.md\x00100755 bbbb 0\tscripts/run.sh\x00120000 cccc 0\tlink\x00160000 dddd 0\tvendor/sub\0";
        assert_eq!(
            parse_staged_files(output),
            Ok(vec![
                tracked("README.md", GitFileMode::RegularFile),
                tracked("scripts/run.sh", GitFileMode::ExecutableFile),
                tracked("link", GitFileMode::SymbolicLink),
                tracked("vendor/sub", GitFileMode::Submodule),
            ])
        );
    }

    #[test]
    fn conflicting_stages_of_one_path_list_it_once() {
        let output = "100644 aaaa 1\tfile name with spaces\x00100755 bbbb 2\tfile name with spaces\x00100644 cccc 3\tfile name with spaces\0";
        assert_eq!(
            parse_staged_files(output),
            Ok(vec![tracked(
                "file name with spaces",
                GitFileMode::RegularFile
            )])
        );
    }

    #[test]
    fn unrecognized_staged_entries_are_errors() {
        assert_eq!(
            parse_staged_files("100600 aaaa 0\tfile\0"),
            Err(GitError::UnrecognizedIndexEntry(
                "100600 aaaa 0\tfile".to_owned()
            ))
        );
        assert_eq!(
            parse_staged_files("no tab here\0"),
            Err(GitError::UnrecognizedIndexEntry("no tab here".to_owned()))
        );
        assert_eq!(
            parse_staged_files("\tfile\0"),
            Err(GitError::UnrecognizedIndexEntry("\tfile".to_owned()))
        );
    }

    #[test]
    fn untracked_entries_have_no_recorded_mode() {
        assert_eq!(
            parse_untracked_files("new.yml\0dir/other.yml\0"),
            vec![
                GitListedFile {
                    path: "new.yml".to_owned(),
                    recorded_mode: GitRecordedMode::Untracked,
                },
                GitListedFile {
                    path: "dir/other.yml".to_owned(),
                    recorded_mode: GitRecordedMode::Untracked,
                },
            ]
        );
    }

    #[test]
    fn git_errors_describe_their_cause() {
        assert_eq!(
            GitError::CouldNotStart(io::ErrorKind::PermissionDenied).to_string(),
            "git could not start: permission denied"
        );
        assert_eq!(
            GitError::CommandFailed {
                arguments: vec!["ls-files".to_owned(), "--stage".to_owned()],
                exit_status: Some(128),
                standard_error: "fatal: bad index\n".to_owned(),
            }
            .to_string(),
            "git ls-files --stage failed with exit status 128: fatal: bad index"
        );
        assert_eq!(
            GitError::CommandFailed {
                arguments: vec!["ls-files".to_owned()],
                exit_status: None,
                standard_error: String::new(),
            }
            .to_string(),
            "git ls-files failed"
        );
        assert_eq!(
            GitError::OutputIsNotUtf8.to_string(),
            "git printed a path that is not UTF-8"
        );
        assert_eq!(
            GitError::UnrecognizedIndexEntry("x".to_owned()).to_string(),
            "git printed an unrecognized index entry \"x\""
        );
    }
}
