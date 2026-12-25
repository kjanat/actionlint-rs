mod remote_repository_files;

use std::io;
use std::path::Path;

use actionlint_project_model::host_ports::{
    DirectoryEntry, DirectoryEntryKind, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    FileSystemFailure,
};
use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;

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
    similar_asserts::assert_eq!(
        actual: file_system.entry_kind(Path::new("repo")),
        expected: Ok(Some(EntryKindAfterFollowingLinks::Directory))
    );
    similar_asserts::assert_eq!(
        actual: file_system.entry_kind(Path::new("./repo/action.yml")),
        expected: Ok(Some(EntryKindAfterFollowingLinks::File))
    );
    similar_asserts::assert_eq!(actual: file_system.entry_kind(Path::new("repo/missing")), expected: Ok(None));
    similar_asserts::assert_eq!(
        actual: file_system.read_directory(Path::new("repo")),
        expected: Ok(vec![
            entry(".github", DirectoryEntryKind::Directory),
            entry("action.yml", DirectoryEntryKind::File),
        ])
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_directory(Path::new(".")),
        expected: Ok(vec![entry("repo", DirectoryEntryKind::Directory)])
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_text_file(Path::new("repo/action.yml")),
        expected: Ok("name: a\n".to_owned())
    );
}

#[test]
fn in_memory_reads_fail_like_the_operating_system() {
    let file_system = InMemoryFileSystem::new().with_file("repo/action.yml", "name: a\n");
    let missing = file_system
        .read_text_file(Path::new("repo/action.yaml"))
        .unwrap_err();
    assert!(missing.is_not_found(), "{missing:?}");
    similar_asserts::assert_eq!(
        actual: missing.to_string(),
        expected: format!("repo/action.yaml: {}", io::ErrorKind::NotFound)
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_directory(Path::new("elsewhere")),
        expected: Err(FileSystemError::new(
            Path::new("elsewhere"),
            FileSystemFailure::Io(io::ErrorKind::NotFound)
        ))
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_text_file(Path::new("repo")),
        expected: Err(FileSystemError::new(
            Path::new("repo"),
            FileSystemFailure::Io(io::ErrorKind::IsADirectory)
        ))
    );
    let not_a_directory = file_system
        .read_directory(Path::new("repo/action.yml"))
        .unwrap_err();
    similar_asserts::assert_eq!(
        actual: not_a_directory.failure,
        expected: FileSystemFailure::Io(io::ErrorKind::NotADirectory)
    );
    assert!(!not_a_directory.is_not_found(), "{not_a_directory:?}");
}
