use std::collections::BTreeSet;
use std::io::Write;
use std::io::{self};
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

use actionlint_project_loading::host_ports::GitError;
use actionlint_project_loading::host_ports::GitIgnoreFileMatches;
use actionlint_project_loading::host_ports::GitRepository;
use actionlint_project_loading::host_ports::GitWorkingTreeListing;

use crate::git_output_parsing::parse_ignore_matches;
use crate::git_output_parsing::parse_staged_files;
use crate::git_output_parsing::parse_untracked_files;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkingTreeLocation {
    InsideWorkingTree,
    OutsideWorkingTree,
    GitUnavailable,
}

const CHECK_IGNORE_ARGUMENTS: [&str; 4] = ["check-ignore", "--verbose", "-z", "--stdin"];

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

    fn working_tree_location(&self, directory: &Path) -> Result<WorkingTreeLocation, GitError> {
        match self.invoke(directory, &["rev-parse", "--is-inside-work-tree"]) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(WorkingTreeLocation::GitUnavailable)
            }
            Err(error) => Err(GitError::CouldNotStart(error.kind())),
            Ok(output) if output.status.success() && output.stdout.trim_ascii() == b"true" => {
                Ok(WorkingTreeLocation::InsideWorkingTree)
            }
            Ok(_) => Ok(WorkingTreeLocation::OutsideWorkingTree),
        }
    }

    fn check_ignore(&self, directory: &Path, paths: &[String]) -> Result<String, GitError> {
        let mut child = Command::new(&self.program)
            .arg("-C")
            .arg(directory)
            .args(CHECK_IGNORE_ARGUMENTS)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| GitError::CouldNotStart(error.kind()))?;
        let input: Vec<u8> = paths
            .iter()
            .flat_map(|path| path.bytes().chain([0]))
            .collect();
        if let Some(mut stdin) = child.stdin.take() {
            match stdin.write_all(&input) {
                Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
                    return Err(GitError::CouldNotStart(error.kind()));
                }
                Ok(()) | Err(_) => {}
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|error| GitError::CouldNotStart(error.kind()))?;
        let no_path_ignored = output.status.code() == Some(1) && output.stderr.is_empty();
        if !output.status.success() && !no_path_ignored {
            return Err(GitError::CommandFailed {
                arguments: CHECK_IGNORE_ARGUMENTS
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
    fn paths_matched_by_ignore_files(
        &self,
        directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        match self.working_tree_location(directory)? {
            WorkingTreeLocation::GitUnavailable => Ok(GitIgnoreFileMatches::GitUnavailable),
            WorkingTreeLocation::OutsideWorkingTree => {
                Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
            }
            WorkingTreeLocation::InsideWorkingTree if paths.is_empty() => {
                Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
            }
            WorkingTreeLocation::InsideWorkingTree => {
                parse_ignore_matches(&self.check_ignore(directory, paths)?)
                    .map(GitIgnoreFileMatches::Matched)
            }
        }
    }

    fn list_files(&self, directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        match self.working_tree_location(directory)? {
            WorkingTreeLocation::GitUnavailable => {
                return Ok(GitWorkingTreeListing::GitUnavailable);
            }
            WorkingTreeLocation::OutsideWorkingTree => {
                return Ok(GitWorkingTreeListing::NotInsideWorkingTree);
            }
            WorkingTreeLocation::InsideWorkingTree => {}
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
