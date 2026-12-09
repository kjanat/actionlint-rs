use indoc::indoc;
mod remote_repository_files;

use std::io;
use std::path::{Path, PathBuf};

use actionlint_host_interfaces::{
    DirectoryEntry, DirectoryEntryKind, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    FileSystemFailure, GitCommandLine, GitError, GitFileMode, GitIgnoreFileMatches,
    GitRecordedMode, GitRepository, GitWorkingTreeListing, InMemoryFileSystem, NativeFileSystem,
};
use std::collections::BTreeSet;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn entry(name: &str, kind: DirectoryEntryKind) -> DirectoryEntry {
    DirectoryEntry {
        name: name.to_owned(),
        kind,
    }
}

#[test]
fn in_memory_files_imply_their_directories() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", "on: push\n")
        .with_file("./repo/action.yml", "name: a\n");
    assert_eq!(
        file_system.entry_kind(Path::new("repo")),
        Ok(Some(EntryKindAfterFollowingLinks::Directory))
    );
    assert_eq!(
        file_system.entry_kind(Path::new("./repo/action.yml")),
        Ok(Some(EntryKindAfterFollowingLinks::File))
    );
    assert_eq!(file_system.entry_kind(Path::new("repo/missing")), Ok(None));
    assert_eq!(
        file_system.read_directory(Path::new("repo")),
        Ok(vec![
            entry(".github", DirectoryEntryKind::Directory),
            entry("action.yml", DirectoryEntryKind::File),
        ])
    );
    assert_eq!(
        file_system.read_directory(Path::new(".")),
        Ok(vec![entry("repo", DirectoryEntryKind::Directory)])
    );
    assert_eq!(
        file_system.read_text_file(Path::new("repo/action.yml")),
        Ok("name: a\n".to_owned())
    );
}

#[test]
fn in_memory_reads_fail_like_the_operating_system() {
    let file_system = InMemoryFileSystem::new().with_file("repo/action.yml", "name: a\n");
    let missing = file_system
        .read_text_file(Path::new("repo/action.yaml"))
        .unwrap_err();
    assert!(missing.is_not_found());
    assert_eq!(missing.to_string(), "repo/action.yaml: entity not found");
    assert!(
        file_system
            .read_directory(Path::new("elsewhere"))
            .unwrap_err()
            .is_not_found()
    );
    let not_a_directory = file_system
        .read_directory(Path::new("repo/action.yml"))
        .unwrap_err();
    assert_eq!(
        not_a_directory.failure,
        FileSystemFailure::Io(io::ErrorKind::NotADirectory)
    );
    assert!(!not_a_directory.is_not_found());
}

#[test]
fn native_file_system_reads_kinds_directories_and_text() {
    let file_system = NativeFileSystem;
    let fixtures = fixtures();
    assert_eq!(
        file_system.entry_kind(&fixtures),
        Ok(Some(EntryKindAfterFollowingLinks::Directory))
    );
    assert_eq!(
        file_system.entry_kind(&fixtures.join("utf8-text.txt")),
        Ok(Some(EntryKindAfterFollowingLinks::File))
    );
    assert_eq!(file_system.entry_kind(&fixtures.join("missing")), Ok(None));
    assert_eq!(
        file_system.read_directory(&fixtures),
        Ok(vec![
            entry("git-that-fails-to-list-files", DirectoryEntryKind::File),
            entry(
                "git-that-lists-a-path-that-is-not-utf8",
                DirectoryEntryKind::File
            ),
            entry("latin1-text.txt", DirectoryEntryKind::File),
            entry("utf8-text.txt", DirectoryEntryKind::File),
        ])
    );
    assert_eq!(
        file_system.read_text_file(&fixtures.join("utf8-text.txt")),
        Ok("hello\n".to_owned())
    );
}

#[test]
fn native_file_system_reports_typed_failures() {
    let file_system = NativeFileSystem;
    let fixtures = fixtures();
    let latin1 = fixtures.join("latin1-text.txt");
    let error = file_system.read_text_file(&latin1).unwrap_err();
    assert_eq!(
        error,
        FileSystemError {
            path: latin1.clone(),
            failure: FileSystemFailure::TextIsNotUtf8
        }
    );
    assert_eq!(
        error.to_string(),
        format!("{}: the file is not UTF-8 text", latin1.display())
    );
    assert!(
        file_system
            .read_text_file(&fixtures.join("missing"))
            .unwrap_err()
            .is_not_found()
    );
    assert_eq!(
        file_system
            .read_directory(&fixtures.join("utf8-text.txt"))
            .unwrap_err()
            .failure,
        FileSystemFailure::Io(io::ErrorKind::NotADirectory)
    );
    assert_eq!(
        file_system
            .entry_kind(&fixtures.join("utf8-text.txt/child"))
            .unwrap_err()
            .failure,
        FileSystemFailure::Io(io::ErrorKind::NotADirectory)
    );
}

#[cfg(unix)]
#[test]
fn native_directory_listing_rejects_names_that_are_not_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("name-that-is-not-utf8");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(OsStr::from_bytes(b"caf\xe9")), "").unwrap();
    let error = NativeFileSystem.read_directory(&directory).unwrap_err();
    assert_eq!(error.failure, FileSystemFailure::EntryNameIsNotUtf8);
    assert_eq!(
        error.to_string(),
        format!(
            "{}: the directory holds a name that is not UTF-8",
            directory.display()
        )
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[cfg(unix)]
#[test]
fn native_directory_listing_marks_symbolic_links_as_symbolic_links() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("symbolic-link-listing");
    std::fs::create_dir_all(&directory).unwrap();
    let link = directory.join("link");
    if std::fs::symlink_metadata(&link).is_err() {
        std::os::unix::fs::symlink(".", &link).unwrap();
    }
    assert_eq!(
        NativeFileSystem.read_directory(&directory),
        Ok(vec![entry("link", DirectoryEntryKind::SymbolicLink)])
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn git_lists_tracked_files_with_their_recorded_modes() {
    let listing = GitCommandLine::new("git")
        .list_files(Path::new(env!("CARGO_MANIFEST_DIR")))
        .unwrap();
    let GitWorkingTreeListing::Listed(files) = listing else {
        panic!("the crate directory is inside the repository: {listing:?}");
    };
    let manifest = files.iter().find(|file| file.path == "Cargo.toml").unwrap();
    assert_eq!(
        manifest.recorded_mode,
        GitRecordedMode::Tracked(GitFileMode::RegularFile)
    );
    let mut paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let sorted = {
        let mut sorted = paths.clone();
        sorted.sort_unstable();
        sorted
    };
    assert_eq!(paths, sorted);
    paths.retain(|path| path.starts_with("tests/fixtures/"));
    assert!(paths.contains(&"tests/fixtures/utf8-text.txt"), "{paths:?}");
}

#[test]
fn git_outside_a_working_tree_lists_nothing() {
    assert_eq!(
        GitCommandLine::new("git").list_files(&std::env::temp_dir()),
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    );
}

#[test]
fn a_missing_git_program_means_git_is_unavailable() {
    assert_eq!(
        GitCommandLine::new("actionlint-test-program-that-does-not-exist")
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        Ok(GitWorkingTreeListing::GitUnavailable)
    );
}

#[cfg(unix)]
#[test]
fn a_git_program_that_cannot_start_is_an_error() {
    assert_eq!(
        GitCommandLine::new(env!("CARGO_MANIFEST_DIR"))
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        Err(GitError::CouldNotStart(io::ErrorKind::PermissionDenied))
    );
}

#[cfg(unix)]
#[test]
fn a_failed_listing_is_an_error_with_the_git_output() {
    assert_eq!(
        GitCommandLine::new(fixtures().join("git-that-fails-to-list-files"))
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        Err(GitError::CommandFailed {
            arguments: vec!["ls-files".to_owned(), "--stage".to_owned(), "-z".to_owned()],
            exit_status: Some(3),
            standard_error: "listing failed\n".to_owned(),
        })
    );
}

#[cfg(unix)]
#[test]
fn a_listed_path_that_is_not_utf8_is_an_error() {
    assert_eq!(
        GitCommandLine::new(fixtures().join("git-that-lists-a-path-that-is-not-utf8"))
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        Err(GitError::OutputIsNotUtf8)
    );
}

fn paths(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn git_reports_absent_paths_that_a_git_ignore_file_matches() {
    let repository = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-ignore-repository");
    if repository.exists() {
        std::fs::remove_dir_all(&repository).unwrap();
    }
    std::fs::create_dir_all(repository.join("action")).unwrap();
    let initialized = std::process::Command::new("git")
        .arg("init")
        .arg("--quiet")
        .arg(&repository)
        .status()
        .unwrap();
    assert!(initialized.success());
    std::fs::write(
        repository.join(".gitignore"),
        indoc! {r#"
            /action.mjs
            dist/
            !dist/kept.js
            *.gen.js
            !kept.gen.js
        "#},
    )
    .unwrap();
    std::fs::write(repository.join(".git/info/exclude"), "local.js\n").unwrap();
    let git = GitCommandLine::new("git");
    assert_eq!(
        git.paths_matched_by_ignore_files(
            &repository,
            &paths(&[
                "action.mjs",
                "dist/index.js",
                "dist/kept.js",
                "other.gen.js",
                "kept.gen.js",
                "local.js",
                "main.js"
            ])
        ),
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::from([
            "action.mjs".to_owned(),
            "dist/index.js".to_owned(),
            "dist/kept.js".to_owned(),
            "other.gen.js".to_owned()
        ])))
    );
    assert_eq!(
        git.paths_matched_by_ignore_files(&repository, &paths(&["main.js"])),
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    );
    assert_eq!(
        git.paths_matched_by_ignore_files(&repository, &[]),
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    );
    std::fs::remove_dir_all(&repository).unwrap();
}

#[test]
fn ignore_matching_outside_a_working_tree_or_without_git_matches_nothing() {
    assert_eq!(
        GitCommandLine::new("git")
            .paths_matched_by_ignore_files(&std::env::temp_dir(), &paths(&["a.js"])),
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    );
    assert_eq!(
        GitCommandLine::new("actionlint-test-program-that-does-not-exist")
            .paths_matched_by_ignore_files(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &paths(&["a.js"])
            ),
        Ok(GitIgnoreFileMatches::GitUnavailable)
    );
}

#[cfg(unix)]
#[test]
fn a_failed_ignore_check_is_an_error_with_the_git_output() {
    assert_eq!(
        GitCommandLine::new(fixtures().join("git-that-fails-to-list-files"))
            .paths_matched_by_ignore_files(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &paths(&["a.js"])
            ),
        Err(GitError::CommandFailed {
            arguments: paths(&["check-ignore", "--verbose", "-z", "--stdin"]),
            exit_status: Some(3),
            standard_error: "listing failed\n".to_owned(),
        })
    );
    assert_eq!(
        GitCommandLine::new(fixtures().join("git-that-lists-a-path-that-is-not-utf8"))
            .paths_matched_by_ignore_files(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &paths(&["a.js"])
            ),
        Err(GitError::OutputIsNotUtf8)
    );
    assert_eq!(
        GitCommandLine::new(env!("CARGO_MANIFEST_DIR")).paths_matched_by_ignore_files(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &paths(&["a.js"])
        ),
        Err(GitError::CouldNotStart(io::ErrorKind::PermissionDenied))
    );
}
