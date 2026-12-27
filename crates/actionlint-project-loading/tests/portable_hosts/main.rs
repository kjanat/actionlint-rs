mod remote_repository_files;

use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::DirectoryEntry;
use actionlint_project_loading::host_ports::DirectoryEntryKind;
use actionlint_project_loading::host_ports::EntryKindAfterFollowingLinks;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::FileSystemFailure;
use actionlint_project_loading::hosts_without_effects::EmptyWorkspaceFolders;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;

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
fn an_in_memory_file_of_bytes_reads_as_bytes_and_as_text_only_when_it_is_utf8() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/action.yml", "name: a\n")
        .with_file_of_bytes("repo/plugin.wasm", b"\0asm\xff");
    let bytes = |path: &str| {
        file_system
            .read_file_bytes(Path::new(path))
            .map_err(|error| error.kind())
    };
    similar_asserts::assert_eq!(
        actual: [
            bytes("repo/action.yml"),
            bytes("./repo/plugin.wasm"),
            bytes("repo/missing.wasm"),
            bytes("repo"),
        ],
        expected: [
            Ok(b"name: a\n".to_vec()),
            Ok(b"\0asm\xff".to_vec()),
            Err(io::ErrorKind::NotFound),
            Err(io::ErrorKind::IsADirectory),
        ]
    );
    similar_asserts::assert_eq!(
        actual: file_system.read_text_file(Path::new("repo/plugin.wasm")),
        expected: Err(FileSystemError::new(
            Path::new("repo/plugin.wasm"),
            FileSystemFailure::TextIsNotUtf8
        ))
    );
}

#[test]
fn an_in_memory_file_at_an_absolute_path_lies_outside_every_relative_directory() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/action.yml", "name: a\n")
        .with_file("/plugins/plugin.wasm", "");
    similar_asserts::assert_eq!(
        actual: ["", "/"].map(|directory| file_system.read_directory(Path::new(directory))),
        expected: [
            Ok(vec![entry("repo", DirectoryEntryKind::Directory)]),
            Ok(vec![entry("plugins", DirectoryEntryKind::Directory)]),
        ]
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

#[test]
fn a_workspace_folder_is_an_empty_directory_and_nothing_else_exists() {
    let roots = [PathBuf::from("/workspace")];
    let folders = EmptyWorkspaceFolders::new(&roots);
    let root = Path::new("/workspace");
    let inside = Path::new("/workspace/action.yml");
    similar_asserts::assert_eq!(
        actual: folders.entry_kind(root),
        expected: Ok(Some(EntryKindAfterFollowingLinks::Directory))
    );
    similar_asserts::assert_eq!(actual: folders.entry_kind(inside), expected: Ok(None));
    similar_asserts::assert_eq!(actual: folders.read_directory(root), expected: Ok(Vec::new()));
    assert!(folders.read_directory(inside).unwrap_err().is_not_found());
    similar_asserts::assert_eq!(
        actual: folders.read_text_file(root).unwrap_err().failure,
        expected: FileSystemFailure::Io(io::ErrorKind::IsADirectory)
    );
    assert!(folders.read_text_file(inside).unwrap_err().is_not_found());
    similar_asserts::assert_eq!(
        actual: [root, inside].map(|path| {
            folders
                .read_file_bytes(path)
                .map_err(|error| error.kind())
        }),
        expected: [
            Err(io::ErrorKind::IsADirectory),
            Err(io::ErrorKind::NotFound),
        ]
    );
    similar_asserts::assert_eq!(actual: folders.working_directory(), expected: None);
    similar_asserts::assert_eq!(
        actual: folders.path_with_symbolic_links_resolved(inside),
        expected: Ok(inside.to_path_buf())
    );
}
