use indoc::indoc;
mod atomic_file_write;
mod remote_file_disk_cache;

use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use actionlint_native_host_implementations::clock::Clock;
use actionlint_native_host_implementations::clock::SystemClock;
use actionlint_native_host_implementations::clock::today_in_utc;
use actionlint_native_host_implementations::git_command_line::GitCommandLine;
use actionlint_native_host_implementations::github_remote_files_with_disk_cache::github_token_from_environment;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_project_loading::host_ports::BearerToken;
use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::DirectoryEntryKind;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::FileSystemFailure;
#[cfg(unix)]
use actionlint_project_loading::host_ports::GitError;
use actionlint_project_loading::host_ports::GitFileMode;
use actionlint_project_loading::host_ports::GitIgnoreFileMatches;
use actionlint_project_loading::host_ports::GitListedFile;
use actionlint_project_loading::host_ports::GitRecordedMode;
use actionlint_project_loading::host_ports::GitRepository;
use actionlint_project_loading::host_ports::GitWorkingTreeListing;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use std::collections::BTreeSet;

#[cfg(unix)]
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn entry(name: &str, kind: DirectoryEntryKind) -> DirectoryEntry {
    DirectoryEntry {
        name: name.to_owned(),
        kind,
    }
}

fn emptied_directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if std::fs::symlink_metadata(&directory).is_ok() {
        std::fs::remove_dir_all(&directory).unwrap();
    }
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn native_file_system_reads_kinds_directories_and_text() {
    let directory = emptied_directory("kinds-directories-and-text");
    std::fs::create_dir(directory.join("nested")).unwrap();
    std::fs::write(directory.join("nested/inner.txt"), "inner\n").unwrap();
    std::fs::write(directory.join("text.txt"), "hello\n").unwrap();
    let file_system = NativeFileSystem;
    similar_asserts::assert_eq!(
        actual: [
            file_system.entry_kind(&directory),
            file_system.entry_kind(&directory.join("text.txt")),
            file_system.entry_kind(&directory.join("missing")),
        ],
        expected: [
            Ok(Some(EntryKindAfterFollowingLinks::Directory)),
            Ok(Some(EntryKindAfterFollowingLinks::File)),
            Ok(None),
        ]
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_directory(&directory),
        expected: Ok(vec![
            entry("nested", DirectoryEntryKind::Directory),
            entry("text.txt", DirectoryEntryKind::File),
        ])
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_text_file(&directory.join("text.txt")),
        expected: Ok("hello\n".to_owned())
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn native_file_system_reads_bytes_and_keeps_the_text_of_the_operating_system_in_a_failure() {
    let directory = emptied_directory("file-bytes");
    let file = directory.join("plugin.wasm");
    std::fs::write(&file, b"\0asm\xff").unwrap();
    let missing = directory.join("missing.wasm");
    similar_asserts::assert_eq!(
        actual: [&file, &missing].map(|path| {
            NativeFileSystem
                .read_file_bytes(path)
                .map_err(|error| error.to_string())
        }),
        expected: [
            Ok(b"\0asm\xff".to_vec()),
            Err(std::fs::read(&missing).unwrap_err().to_string()),
        ]
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn native_file_system_reports_typed_failures() {
    let directory = emptied_directory("typed-failures");
    let latin1 = directory.join("latin1.txt");
    std::fs::write(&latin1, b"caf\xe9\n").unwrap();
    let file_system = NativeFileSystem;
    let not_utf8 = FileSystemError::new(&latin1, FileSystemFailure::TextIsNotUtf8);
    similar_asserts::assert_eq!(
        actual: file_system.read_text_file(&latin1),
        expected: Err(not_utf8.clone())
    );
    similar_asserts::assert_eq!(
        actual: not_utf8.to_string(),
        expected: format!("{}: the file is not UTF-8 text", latin1.display())
    );
    let failures = [
        file_system
            .read_text_file(&directory.join("missing"))
            .map(|_| ()),
        file_system.read_directory(&latin1).map(|_| ()),
        file_system.entry_kind(&latin1.join("child")).map(|_| ()),
    ]
    .map(|result| result.map_err(|error| error.failure));
    similar_asserts::assert_eq!(
        actual: failures,
        expected: [
            Err(FileSystemFailure::Io(io::ErrorKind::NotFound)),
            Err(FileSystemFailure::Io(io::ErrorKind::NotADirectory)),
            Err(FileSystemFailure::Io(io::ErrorKind::NotADirectory)),
        ]
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[cfg(unix)]
#[test]
fn a_native_path_with_a_nul_or_through_a_symbolic_link_loop_is_a_typed_failure() {
    let directory = emptied_directory("nul-and-link-loop");
    std::os::unix::fs::symlink("action.yml", directory.join("action.yml")).unwrap();
    let file_system = NativeFileSystem;
    let with_nul = directory.join("nul\0name");
    let link_loop = directory.join("action.yml");
    let kind_of_a_link_loop =
        FileSystemFailure::Io(std::fs::metadata(&link_loop).unwrap_err().kind());
    similar_asserts::assert_eq!(
        actual: [
            kind_of_a_link_loop == FileSystemFailure::Io(io::ErrorKind::NotFound),
            kind_of_a_link_loop == FileSystemFailure::Io(io::ErrorKind::InvalidInput),
        ],
        expected: [false, false],
        "{kind_of_a_link_loop:?}"
    );
    similar_asserts::assert_eq!(
        actual: [
            file_system.read_text_file(&with_nul).map(|_| ()),
            file_system.entry_kind(&with_nul).map(|_| ()),
            file_system.read_text_file(&link_loop).map(|_| ()),
            file_system.entry_kind(&link_loop).map(|_| ()),
        ],
        expected: [
            Err(FileSystemError::new(
                &with_nul,
                FileSystemFailure::Io(io::ErrorKind::InvalidInput)
            )),
            Err(FileSystemError::new(
                &with_nul,
                FileSystemFailure::Io(io::ErrorKind::InvalidInput)
            )),
            Err(FileSystemError::new(&link_loop, kind_of_a_link_loop)),
            Err(FileSystemError::new(&link_loop, kind_of_a_link_loop)),
        ]
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn the_native_file_system_resolves_symbolic_links_and_knows_its_working_directory() {
    let directory = emptied_directory("resolved-links");
    std::fs::write(directory.join("target.txt"), "").unwrap();
    let file_system = NativeFileSystem;
    #[cfg(unix)]
    {
        let resolved_directory = file_system
            .path_with_symbolic_links_resolved(&directory)
            .unwrap();
        std::os::unix::fs::symlink("target.txt", directory.join("link.txt")).unwrap();
        similar_asserts::assert_eq!(
            actual: file_system.path_with_symbolic_links_resolved(&directory.join("link.txt")),
            expected: Ok(resolved_directory.join("target.txt"))
        );
    }
    similar_asserts::assert_eq!(
        actual: file_system.path_with_symbolic_links_resolved(&directory.join("missing")),
        expected: Err(FileSystemError::new(
            &directory.join("missing"),
            FileSystemFailure::Io(io::ErrorKind::NotFound)
        ))
    );
    similar_asserts::assert_eq!(
        actual: file_system.working_directory(),
        expected: std::env::current_dir().ok()
    );
    std::fs::remove_dir_all(&directory).unwrap();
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
    similar_asserts::assert_eq!(actual: error.failure, expected: FileSystemFailure::EntryNameIsNotUtf8);
    similar_asserts::assert_eq!(
        actual: error.to_string(),
        expected: format!(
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
    similar_asserts::assert_eq!(
        actual: NativeFileSystem.read_directory(&directory),
        expected: Ok(vec![entry("link", DirectoryEntryKind::SymbolicLink)])
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

fn run_git(repository: &Path, arguments: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .output()
        .unwrap();
    similar_asserts::assert_eq!(
        actual: output.status.code(),
        expected: Some(0),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn listed(path: &str, recorded_mode: GitRecordedMode) -> GitListedFile {
    GitListedFile {
        path: path.to_owned(),
        recorded_mode,
    }
}

#[test]
fn git_lists_tracked_files_with_their_recorded_modes_and_untracked_files() {
    let repository = emptied_directory("listed-repository");
    run_git(&repository, &["init", "--quiet"]);
    std::fs::create_dir(repository.join("scripts")).unwrap();
    std::fs::write(repository.join("README.md"), "").unwrap();
    std::fs::write(repository.join("scripts/run.sh"), "").unwrap();
    std::fs::write(repository.join("ignored.log"), "").unwrap();
    std::fs::write(repository.join(".gitignore"), "*.log\n").unwrap();
    run_git(&repository, &["add", "README.md", "scripts/run.sh"]);
    run_git(
        &repository,
        &["update-index", "--chmod=+x", "scripts/run.sh"],
    );
    std::fs::write(repository.join("added-later.yml"), "").unwrap();
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new("git").list_files(&repository),
        expected: Ok(GitWorkingTreeListing::Listed(vec![
            listed(".gitignore", GitRecordedMode::Untracked),
            listed(
                "README.md",
                GitRecordedMode::Tracked(GitFileMode::RegularFile)
            ),
            listed("added-later.yml", GitRecordedMode::Untracked),
            listed(
                "scripts/run.sh",
                GitRecordedMode::Tracked(GitFileMode::ExecutableFile)
            ),
        ]))
    );
    std::fs::remove_dir_all(&repository).unwrap();
}

#[test]
fn git_outside_a_working_tree_lists_nothing() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new("git").list_files(&std::env::temp_dir()),
        expected: Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    );
}

#[test]
fn a_missing_git_program_means_git_is_unavailable() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new("actionlint-test-program-that-does-not-exist")
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        expected: Ok(GitWorkingTreeListing::GitUnavailable)
    );
}

#[cfg(unix)]
#[test]
fn a_git_program_that_cannot_start_is_an_error() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new(env!("CARGO_MANIFEST_DIR"))
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        expected: Err(GitError::CouldNotStart(io::ErrorKind::PermissionDenied))
    );
}

#[cfg(unix)]
#[test]
fn a_failed_listing_is_an_error_with_the_git_output() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new(fixtures().join("git-that-fails-to-list-files"))
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        expected: Err(GitError::CommandFailed {
            arguments: vec!["ls-files".to_owned(), "--stage".to_owned(), "-z".to_owned()],
            exit_status: Some(3),
            standard_error: "listing failed\n".to_owned(),
        })
    );
}

#[cfg(unix)]
#[test]
fn a_listed_path_that_is_not_utf8_is_an_error() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new(fixtures().join("git-that-lists-a-path-that-is-not-utf8"))
            .list_files(Path::new(env!("CARGO_MANIFEST_DIR"))),
        expected: Err(GitError::OutputIsNotUtf8)
    );
}

fn paths(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn git_reports_absent_paths_that_a_git_ignore_file_matches() {
    let repository = emptied_directory("check-ignore-repository");
    run_git(&repository, &["init", "--quiet"]);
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
    similar_asserts::assert_eq!(
        actual: git.paths_matched_by_ignore_files(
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
        expected: Ok(GitIgnoreFileMatches::Matched(BTreeSet::from([
            "action.mjs".to_owned(),
            "dist/index.js".to_owned(),
            "dist/kept.js".to_owned(),
            "other.gen.js".to_owned()
        ])))
    );
    similar_asserts::assert_eq!(
        actual: git.paths_matched_by_ignore_files(&repository, &paths(&["main.js"])),
        expected: Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    );
    similar_asserts::assert_eq!(
        actual: git.paths_matched_by_ignore_files(&repository, &[]),
        expected: Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    );
    std::fs::remove_dir_all(&repository).unwrap();
}

#[test]
fn ignore_matching_outside_a_working_tree_or_without_git_matches_nothing() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new("git")
            .paths_matched_by_ignore_files(&std::env::temp_dir(), &paths(&["a.js"])),
        expected: Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    );
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new("actionlint-test-program-that-does-not-exist")
            .paths_matched_by_ignore_files(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &paths(&["a.js"])
            ),
        expected: Ok(GitIgnoreFileMatches::GitUnavailable)
    );
}

#[cfg(unix)]
#[test]
fn a_failed_ignore_check_is_an_error_with_the_git_output() {
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new(fixtures().join("git-that-fails-to-list-files"))
            .paths_matched_by_ignore_files(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &paths(&["a.js"])
            ),
        expected: Err(GitError::CommandFailed {
            arguments: paths(&["check-ignore", "--verbose", "-z", "--stdin"]),
            exit_status: Some(3),
            standard_error: "listing failed\n".to_owned(),
        })
    );
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new(fixtures().join("git-that-lists-a-path-that-is-not-utf8"))
            .paths_matched_by_ignore_files(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &paths(&["a.js"])
            ),
        expected: Err(GitError::OutputIsNotUtf8)
    );
    similar_asserts::assert_eq!(
        actual: GitCommandLine::new(env!("CARGO_MANIFEST_DIR")).paths_matched_by_ignore_files(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &paths(&["a.js"])
        ),
        expected: Err(GitError::CouldNotStart(io::ErrorKind::PermissionDenied))
    );
}

#[test]
fn the_system_clock_reads_the_current_time() {
    let before = SystemTime::now();
    assert!(SystemClock.now() >= before);
}

struct FixedClock(SystemTime);

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        self.0
    }
}

#[test]
fn today_changes_at_midnight_in_utc_and_a_clock_before_1970_reads_as_the_first_day_of_1970() {
    let midnight = UNIX_EPOCH + Duration::from_secs(20_000 * 24 * 60 * 60);
    let second = Duration::from_secs(1);
    similar_asserts::assert_eq!(
        actual: [midnight - second, midnight, UNIX_EPOCH, UNIX_EPOCH - second]
            .map(|time| Some(today_in_utc(&FixedClock(time)))),
        expected: ["2024-10-03", "2024-10-04", "1970-01-01", "1970-01-01"].map(CalendarDate::parse)
    );
}

#[test]
fn tokens_come_from_gh_token_then_github_token() {
    let environment = |gh: &'static str, github: &'static str| {
        move |name: &str| match name {
            "GH_TOKEN" => Some(gh.to_owned()),
            "GITHUB_TOKEN" => Some(github.to_owned()),
            _ => None,
        }
    };
    similar_asserts::assert_eq!(
        actual: github_token_from_environment(environment("first", "second")),
        expected: BearerToken::new("first")
    );
    similar_asserts::assert_eq!(
        actual: github_token_from_environment(environment("", "second")),
        expected: BearerToken::new("second")
    );
    similar_asserts::assert_eq!(actual: github_token_from_environment(environment("", "")), expected: None);
    similar_asserts::assert_eq!(actual: github_token_from_environment(|_| None), expected: None);
}
