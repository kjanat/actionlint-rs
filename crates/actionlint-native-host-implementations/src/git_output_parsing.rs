use std::collections::BTreeSet;

use actionlint_project_loading::host_ports::GitError;
use actionlint_project_loading::host_ports::GitFileMode;
use actionlint_project_loading::host_ports::GitListedFile;
use actionlint_project_loading::host_ports::GitRecordedMode;

const GIT_IGNORE_FILE_NAME: &str = ".gitignore";

fn pattern_source_is_ignore_file_in_working_tree(source: &str) -> bool {
    !source.starts_with('/')
        && source.split('/').all(|segment| segment != "..")
        && source.rsplit('/').next() == Some(GIT_IGNORE_FILE_NAME)
}

pub(crate) fn parse_ignore_matches(output: &str) -> Result<BTreeSet<String>, GitError> {
    let fields: Vec<&str> = output.split('\0').collect();
    let fields = match fields.split_last() {
        Some((&"", fields)) => fields,
        Some(_) | None => fields.as_slice(),
    };
    let mut matched = BTreeSet::new();
    for record in fields.chunks(4) {
        let [source, _line, pattern, path] = record else {
            return Err(GitError::UnrecognizedIgnoreMatch(record.join("\0")));
        };
        if !pattern.starts_with('!') && pattern_source_is_ignore_file_in_working_tree(source) {
            matched.insert((*path).to_owned());
        }
    }
    Ok(matched)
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
        let output = concat!(
            "100644 aaaa 0\tREADME.md\0",
            "100755 bbbb 0\tscripts/run.sh\0",
            "120000 cccc 0\tlink\0",
            "160000 dddd 0\tvendor/sub\0",
        );
        similar_asserts::assert_eq!(
            actual: parse_staged_files(output),
            expected: Ok(vec![
                tracked("README.md", GitFileMode::RegularFile),
                tracked("scripts/run.sh", GitFileMode::ExecutableFile),
                tracked("link", GitFileMode::SymbolicLink),
                tracked("vendor/sub", GitFileMode::Submodule),
            ])
        );
    }

    #[test]
    fn conflicting_stages_of_one_path_list_it_once() {
        let output = concat!(
            "100644 aaaa 1\tfile name with spaces\0",
            "100755 bbbb 2\tfile name with spaces\0",
            "100644 cccc 3\tfile name with spaces\0",
        );
        similar_asserts::assert_eq!(
            actual: parse_staged_files(output),
            expected: Ok(vec![tracked(
                "file name with spaces",
                GitFileMode::RegularFile
            )])
        );
    }

    #[test]
    fn unrecognized_staged_entries_are_errors() {
        similar_asserts::assert_eq!(
            actual: parse_staged_files("100600 aaaa 0\tfile\0"),
            expected: Err(GitError::UnrecognizedIndexEntry(
                "100600 aaaa 0\tfile".to_owned()
            ))
        );
        similar_asserts::assert_eq!(
            actual: parse_staged_files("no tab here\0"),
            expected: Err(GitError::UnrecognizedIndexEntry("no tab here".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: parse_staged_files("\tfile\0"),
            expected: Err(GitError::UnrecognizedIndexEntry("\tfile".to_owned()))
        );
    }

    #[test]
    fn untracked_entries_have_no_recorded_mode() {
        similar_asserts::assert_eq!(
            actual: parse_untracked_files("new.yml\0dir/other.yml\0"),
            expected: vec![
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
    fn ignore_matches_keep_paths_ignored_by_a_git_ignore_file_in_the_working_tree() {
        let output = concat!(
            ".gitignore\x0010\0/action.mjs\0action.mjs\0",
            "dist/.gitignore\x001\0*\0dist/a.js\0",
            ".gitignore\x003\0!keep.js\0keep.js\0",
            ".git/info/exclude\x001\0local.js\0local.js\0",
            "/home/user/.gitignore\x002\0global.js\0global.js\0",
            "../.gitignore\x001\0up.js\0up.js\0",
        );
        similar_asserts::assert_eq!(
            actual: parse_ignore_matches(output),
            expected: Ok(BTreeSet::from([
                "action.mjs".to_owned(),
                "dist/a.js".to_owned()
            ]))
        );
        similar_asserts::assert_eq!(
            actual: parse_ignore_matches(""),
            expected: Ok(BTreeSet::new())
        );
        similar_asserts::assert_eq!(
            actual: parse_ignore_matches(".gitignore\x001\0x\0"),
            expected: Err(GitError::UnrecognizedIgnoreMatch(
                ".gitignore\x001\0x".to_owned()
            ))
        );
    }
}
