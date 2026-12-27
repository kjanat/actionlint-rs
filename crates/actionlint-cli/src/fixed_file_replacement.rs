use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use actionlint_native_host_implementations::atomic_file_write::ExistingTemporaryFile;
use actionlint_native_host_implementations::atomic_file_write::FileSynchronization;
use actionlint_native_host_implementations::atomic_file_write::StagedFile;
use actionlint_native_host_implementations::atomic_file_write::StagedFileOptions;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_project_loading::host_ports::FileSystem;

static NEXT_STAGED_FILE_NUMBER: AtomicU64 = AtomicU64::new(0);

pub struct FixedFile {
    pub path: String,
    pub text_read_by_the_check: String,
    pub fixed_text: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FixedFileReplacements {
    pub written: Vec<String>,
    pub changed_after_the_check: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FixedFileReplacementFailure {
    pub path: String,
    pub detail: String,
    pub written: Vec<String>,
}

impl fmt::Display for FixedFileReplacementFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path, self.detail)?;
        if !self.written.is_empty() {
            write!(
                formatter,
                ", and the fixes of {} were written before the failure",
                self.written.join(", ")
            )?;
        }
        Ok(())
    }
}

struct StagedReplacement<'file> {
    file: &'file FixedFile,
    staged: StagedFile,
}

pub struct StagedReplacements<'file> {
    staged: Vec<StagedReplacement<'file>>,
    changed_after_the_check: Vec<String>,
}

fn unchanged_since_the_check(file: &FixedFile) -> Result<bool, FixedFileReplacementFailure> {
    NativeFileSystem
        .read_text_file(Path::new(&file.path))
        .map(|current| current == file.text_read_by_the_check)
        .map_err(|error| FixedFileReplacementFailure {
            path: file.path.clone(),
            detail: error.to_string(),
            written: Vec::new(),
        })
}

fn stage(file: &FixedFile) -> std::io::Result<StagedReplacement<'_>> {
    let target = fs::canonicalize(&file.path)?;
    let permissions = fs::metadata(&target)?.permissions();
    let file_name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let options = StagedFileOptions {
        temporary_file_name: format!(
            ".{file_name}.actionlint-fix-{}-{}",
            std::process::id(),
            NEXT_STAGED_FILE_NUMBER.fetch_add(1, Ordering::Relaxed)
        )
        .into(),
        existing_temporary_file: ExistingTemporaryFile::Reject,
        permissions: Some(permissions),
        synchronization: FileSynchronization::SynchronizeWithTheDisk,
    };
    let staged = StagedFile::stage(&target, file.fixed_text.as_bytes(), &options)?;
    Ok(StagedReplacement { file, staged })
}

pub fn stage_replacements(
    files: &[FixedFile],
) -> Result<StagedReplacements<'_>, FixedFileReplacementFailure> {
    let mut staged = StagedReplacements {
        staged: Vec::with_capacity(files.len()),
        changed_after_the_check: Vec::new(),
    };
    for file in files {
        if !unchanged_since_the_check(file)? {
            staged.changed_after_the_check.push(file.path.clone());
            continue;
        }
        let replacement = stage(file).map_err(|error| FixedFileReplacementFailure {
            path: file.path.clone(),
            detail: error.to_string(),
            written: Vec::new(),
        })?;
        staged.staged.push(replacement);
    }
    Ok(staged)
}

pub fn commit_replacements(
    staged: StagedReplacements<'_>,
) -> Result<FixedFileReplacements, FixedFileReplacementFailure> {
    let mut replacements = FixedFileReplacements {
        written: Vec::new(),
        changed_after_the_check: staged.changed_after_the_check,
    };
    for replacement in staged.staged {
        let path = replacement.file.path.clone();
        let unchanged = unchanged_since_the_check(replacement.file).map_err(|failure| {
            FixedFileReplacementFailure {
                written: replacements.written.clone(),
                ..failure
            }
        })?;
        if !unchanged {
            replacements.changed_after_the_check.push(path);
            continue;
        }
        replacement
            .staged
            .replace_target()
            .map_err(|error| FixedFileReplacementFailure {
                path: path.clone(),
                detail: error.to_string(),
                written: replacements.written.clone(),
            })?;
        replacements.written.push(path);
    }
    Ok(replacements)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use super::*;

    fn fresh_directory(name: &str) -> PathBuf {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(name);
        match fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn fixed(path: &Path, read: &str, fixed_text: &str) -> FixedFile {
        FixedFile {
            path: path.to_string_lossy().into_owned(),
            text_read_by_the_check: read.to_owned(),
            fixed_text: fixed_text.to_owned(),
        }
    }

    fn entries(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_that_changed_after_the_check_keeps_its_new_text() {
        let directory = fresh_directory("fixed-file-replacement-changed");
        let unchanged = directory.join("unchanged.yml");
        let changed = directory.join("changed.yml");
        fs::write(&unchanged, "before\n").unwrap();
        fs::write(&changed, "edited after the check\n").unwrap();
        fs::set_permissions(&unchanged, fs::Permissions::from_mode(0o640)).unwrap();
        let files = [
            fixed(&unchanged, "before\n", "after\n"),
            fixed(&changed, "before\n", "after\n"),
        ];
        let staged = stage_replacements(&files).unwrap();
        let replacements = commit_replacements(staged).unwrap();
        similar_asserts::assert_eq!(
            actual: replacements,
            expected: FixedFileReplacements {
                written: vec![unchanged.to_string_lossy().into_owned()],
                changed_after_the_check: vec![changed.to_string_lossy().into_owned()],
            }
        );
        similar_asserts::assert_eq!(actual: fs::read_to_string(&unchanged).unwrap(), expected: "after\n");
        similar_asserts::assert_eq!(
            actual: fs::metadata(&unchanged).unwrap().permissions().mode() & 0o777,
            expected: 0o640
        );
        similar_asserts::assert_eq!(
            actual: fs::read_to_string(&changed).unwrap(),
            expected: "edited after the check\n"
        );
        similar_asserts::assert_eq!(actual: entries(&directory), expected: ["changed.yml", "unchanged.yml"]);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_file_that_changes_between_staging_and_commit_keeps_its_new_text() {
        let directory = fresh_directory("fixed-file-replacement-changed-after-staging");
        let file = directory.join("ci.yml");
        fs::write(&file, "before\n").unwrap();
        let files = [fixed(&file, "before\n", "after\n")];
        let staged = stage_replacements(&files).unwrap();
        fs::write(&file, "edited while staged\n").unwrap();
        let replacements = commit_replacements(staged).unwrap();
        similar_asserts::assert_eq!(
            actual: replacements.changed_after_the_check,
            expected: [file.to_string_lossy().into_owned()]
        );
        similar_asserts::assert_eq!(actual: fs::read_to_string(&file).unwrap(), expected: "edited while staged\n");
        similar_asserts::assert_eq!(actual: entries(&directory), expected: ["ci.yml"]);
        fs::remove_dir_all(&directory).unwrap();
    }

    fn two_staged_files(directory: &Path) -> (PathBuf, PathBuf) {
        let first = directory.join("first.yml");
        let second = directory.join("second.yml");
        fs::write(&first, "before\n").unwrap();
        fs::write(&second, "before\n").unwrap();
        (first, second)
    }

    fn assert_failure_after_the_first_file(
        failure: &FixedFileReplacementFailure,
        first: &Path,
        second: &Path,
    ) {
        similar_asserts::assert_eq!(actual: failure.path, expected: second.to_string_lossy());
        similar_asserts::assert_eq!(actual: failure.written, expected: [first.to_string_lossy().into_owned()]);
        similar_asserts::assert_eq!(
            actual: failure.to_string(),
            expected: format!(
                "{}: {}, and the fixes of {} were written before the failure",
                second.display(),
                failure.detail,
                first.display()
            )
        );
        similar_asserts::assert_eq!(actual: fs::read_to_string(first).unwrap(), expected: "after\n");
    }

    #[test]
    fn a_failed_rename_names_the_files_written_before_it() {
        let directory = fresh_directory("fixed-file-replacement-rename-failure");
        let (first, second) = two_staged_files(&directory);
        let files = [
            fixed(&first, "before\n", "after\n"),
            fixed(&second, "before\n", "after\n"),
        ];
        let staged = stage_replacements(&files).unwrap();
        let staged_second = entries(&directory)
            .into_iter()
            .find(|name| name.starts_with(".second.yml.actionlint-fix-"))
            .unwrap();
        fs::remove_file(directory.join(staged_second)).unwrap();
        let failure = commit_replacements(staged).unwrap_err();
        assert_failure_after_the_first_file(&failure, &first, &second);
        similar_asserts::assert_eq!(actual: fs::read_to_string(&second).unwrap(), expected: "before\n");
        similar_asserts::assert_eq!(actual: entries(&directory), expected: ["first.yml", "second.yml"]);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_file_removed_after_staging_fails_the_commit_and_names_the_files_written_before_it() {
        let directory = fresh_directory("fixed-file-replacement-removed-after-staging");
        let (first, second) = two_staged_files(&directory);
        let files = [
            fixed(&first, "before\n", "after\n"),
            fixed(&second, "before\n", "after\n"),
        ];
        let staged = stage_replacements(&files).unwrap();
        fs::remove_file(&second).unwrap();
        let failure = commit_replacements(staged).unwrap_err();
        assert_failure_after_the_first_file(&failure, &first, &second);
        similar_asserts::assert_eq!(actual: entries(&directory), expected: ["first.yml"]);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn staging_in_a_directory_without_write_permission_writes_nothing() {
        let directory = fresh_directory("fixed-file-replacement-staging-failure");
        let file = directory.join("ci.yml");
        fs::write(&file, "before\n").unwrap();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();
        let files = [fixed(&file, "before\n", "after\n")];
        let failure = stage_replacements(&files).err();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
        let failure = failure.unwrap();
        similar_asserts::assert_eq!(actual: failure.path, expected: file.to_string_lossy());
        similar_asserts::assert_eq!(actual: failure.written, expected: Vec::<String>::new());
        similar_asserts::assert_eq!(actual: fs::read_to_string(&file).unwrap(), expected: "before\n");
        similar_asserts::assert_eq!(actual: entries(&directory), expected: ["ci.yml"]);
        fs::remove_dir_all(&directory).unwrap();
    }
}
