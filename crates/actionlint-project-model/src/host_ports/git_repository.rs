use std::collections::BTreeSet;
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
pub enum GitIgnoreFileMatches {
    Matched(BTreeSet<String>),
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
    UnrecognizedIgnoreMatch(String),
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
            Self::UnrecognizedIgnoreMatch(output) => {
                write!(
                    formatter,
                    "git check-ignore printed an unrecognized match {output:?}"
                )
            }
        }
    }
}

impl Error for GitError {}

pub trait GitRepository {
    fn list_files(&self, directory: &Path) -> Result<GitWorkingTreeListing, GitError>;

    fn paths_matched_by_ignore_files(
        &self,
        directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_errors_describe_their_cause() {
        similar_asserts::assert_eq!(
            actual: GitError::CouldNotStart(io::ErrorKind::PermissionDenied).to_string(),
            expected: format!("git could not start: {}", io::ErrorKind::PermissionDenied)
        );
        similar_asserts::assert_eq!(
            actual: GitError::CommandFailed {
                arguments: vec!["ls-files".to_owned(), "--stage".to_owned()],
                exit_status: Some(128),
                standard_error: "fatal: bad index\n".to_owned(),
            }
            .to_string(),
            expected: "git ls-files --stage failed with exit status 128: fatal: bad index"
        );
        similar_asserts::assert_eq!(
            actual: GitError::CommandFailed {
                arguments: vec!["ls-files".to_owned()],
                exit_status: None,
                standard_error: String::new(),
            }
            .to_string(),
            expected: "git ls-files failed"
        );
        similar_asserts::assert_eq!(
            actual: GitError::OutputIsNotUtf8.to_string(),
            expected: "git printed a path that is not UTF-8"
        );
        similar_asserts::assert_eq!(
            actual: GitError::UnrecognizedIndexEntry("x".to_owned()).to_string(),
            expected: "git printed an unrecognized index entry \"x\""
        );
        similar_asserts::assert_eq!(
            actual: GitError::UnrecognizedIgnoreMatch("x".to_owned()).to_string(),
            expected: "git check-ignore printed an unrecognized match \"x\""
        );
    }
}
