use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_native_host_implementations::atomic_file_write::ExistingTemporaryFile;
use actionlint_native_host_implementations::atomic_file_write::FileSynchronization;
use actionlint_native_host_implementations::atomic_file_write::StagedFile;
use actionlint_native_host_implementations::atomic_file_write::StagedFileOptions;

use crate::emptied_directory;

const TEMPORARY_FILE_NAME: &str = "target.txt.temporary";

fn options(existing_temporary_file: ExistingTemporaryFile) -> StagedFileOptions {
    StagedFileOptions {
        temporary_file_name: OsString::from(TEMPORARY_FILE_NAME),
        existing_temporary_file,
        permissions: None,
        synchronization: FileSynchronization::LeaveToTheOperatingSystem,
    }
}

fn files_and_their_texts(directory: &Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                fs::read_to_string(entry.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

fn directory_with_a_target(name: &str) -> (PathBuf, PathBuf) {
    let directory = emptied_directory(name);
    let target = directory.join("target.txt");
    fs::write(&target, "before").unwrap();
    (directory, target)
}

#[test]
fn a_staged_file_changes_its_target_when_it_replaces_it_and_leaves_no_temporary_file() {
    let (directory, target) = directory_with_a_target("staged-file");
    let options = options(ExistingTemporaryFile::Reject);
    let staged = StagedFile::stage(&target, b"dropped", &options).unwrap();
    let while_staged = files_and_their_texts(&directory);
    drop(staged);
    let after_the_drop = files_and_their_texts(&directory);
    StagedFile::stage(&target, b"after", &options)
        .unwrap()
        .replace_target()
        .unwrap();
    let file = |name: &str, text: &str| (name.to_owned(), text.to_owned());
    similar_asserts::assert_eq!(
        actual: (while_staged, after_the_drop, files_and_their_texts(&directory)),
        expected: (
            vec![file("target.txt", "before"), file(TEMPORARY_FILE_NAME, "dropped")],
            vec![file("target.txt", "before")],
            vec![file("target.txt", "after")],
        ),
    );
}

#[test]
fn an_existing_file_at_the_temporary_path_is_overwritten_or_rejected_and_kept() {
    let (directory, target) = directory_with_a_target("staged-file-over-an-existing-file");
    let temporary = directory.join(TEMPORARY_FILE_NAME);
    fs::write(&temporary, "left by another process").unwrap();
    let rejected = StagedFile::stage(&target, b"after", &options(ExistingTemporaryFile::Reject))
        .map_err(|error| error.kind())
        .err();
    let kept = fs::read_to_string(&temporary).unwrap();
    StagedFile::stage(
        &target,
        b"after",
        &options(ExistingTemporaryFile::Overwrite),
    )
    .unwrap()
    .replace_target()
    .unwrap();
    similar_asserts::assert_eq!(
        actual: (rejected, kept, files_and_their_texts(&directory)),
        expected: (
            Some(io::ErrorKind::AlreadyExists),
            "left by another process".to_owned(),
            vec![("target.txt".to_owned(), "after".to_owned())],
        ),
    );
}
