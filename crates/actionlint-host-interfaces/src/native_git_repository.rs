use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::git_repository::{
    GitError, GitRepository, GitWorkingTreeListing, parse_staged_files, parse_untracked_files,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommandLine {
    program: PathBuf,
}

impl GitCommandLine {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    fn invoke(&self, directory: &Path, arguments: &[&str]) -> io::Result<Output> {
        Command::new(&self.program)
            .arg("-C")
            .arg(directory)
            .args(arguments)
            .output()
    }

    fn successful_output(&self, directory: &Path, arguments: &[&str]) -> Result<String, GitError> {
        let output = self
            .invoke(directory, arguments)
            .map_err(|error| GitError::CouldNotStart(error.kind()))?;
        if !output.status.success() {
            return Err(GitError::CommandFailed {
                arguments: arguments
                    .iter()
                    .map(|&argument| argument.to_owned())
                    .collect(),
                exit_status: output.status.code(),
                standard_error: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        String::from_utf8(output.stdout).map_err(|_| GitError::OutputIsNotUtf8)
    }
}

impl GitRepository for GitCommandLine {
    fn list_files(&self, directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        let inside = match self.invoke(directory, &["rev-parse", "--is-inside-work-tree"]) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(GitWorkingTreeListing::GitUnavailable);
            }
            Err(error) => return Err(GitError::CouldNotStart(error.kind())),
            Ok(output) => output.status.success() && output.stdout.trim_ascii() == b"true",
        };
        if !inside {
            return Ok(GitWorkingTreeListing::NotInsideWorkingTree);
        }
        let staged = self.successful_output(directory, &["ls-files", "--stage", "-z"])?;
        let untracked = self.successful_output(
            directory,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )?;
        let mut files = parse_staged_files(&staged)?;
        files.extend(parse_untracked_files(&untracked));
        files.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(GitWorkingTreeListing::Listed(files))
    }
}
