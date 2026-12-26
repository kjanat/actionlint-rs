use std::path::Path;
use std::path::PathBuf;

use actionlint_language_server::RemoteDocumentFiles;
use actionlint_native_host_implementations::atomic_file_write::AtomicFileWriteOptions;
use actionlint_native_host_implementations::atomic_file_write::TemporaryFileNaming;
use actionlint_native_host_implementations::atomic_file_write::write_file_atomically;

const DOCUMENT_WRITE_OPTIONS: AtomicFileWriteOptions<'static> = AtomicFileWriteOptions {
    unix_mode_of_new_directories: 0o777,
    temporary_file_naming: TemporaryFileNaming::InPlaceOfTheExtension,
};

fn is_a_plain_segment(segment: &str) -> bool {
    !segment.is_empty() && segment != "." && segment != ".." && !segment.contains(['\\', ':', '\0'])
}

fn encoded_ref(git_ref: &str) -> String {
    git_ref
        .replace('%', "%25")
        .replace('/', "%2F")
        .replace('\\', "%5C")
        .replace(':', "%3A")
}

fn relative_path_of(name: &str) -> Option<PathBuf> {
    let (location, git_ref) = name.rsplit_once('@')?;
    let segments: Vec<&str> = location.split('/').collect();
    let [host, owner, repository, path @ ..] = segments.as_slice() else {
        return None;
    };
    let git_ref = encoded_ref(git_ref);
    let all_segments = [*host, *owner, *repository, git_ref.as_str()]
        .into_iter()
        .chain(path.iter().copied())
        .collect::<Vec<_>>();
    (!path.is_empty()
        && all_segments
            .iter()
            .all(|segment| is_a_plain_segment(segment)))
    .then(|| all_segments.iter().collect())
}

pub struct RemoteDocumentFilesInDirectory {
    directory: PathBuf,
}

impl RemoteDocumentFilesInDirectory {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }
}

impl RemoteDocumentFiles for RemoteDocumentFilesInDirectory {
    fn file_of(&self, _cache_directory: Option<&Path>, name: &str, text: &str) -> Option<PathBuf> {
        let path = self.directory.join(relative_path_of(name)?);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
            write_file_atomically(&path, text, DOCUMENT_WRITE_OPTIONS).ok()?;
        }
        Some(path)
    }
}

pub struct RemoteDocumentFilesBelowTheProjectCache;

impl RemoteDocumentFiles for RemoteDocumentFilesBelowTheProjectCache {
    fn file_of(&self, cache_directory: Option<&Path>, name: &str, text: &str) -> Option<PathBuf> {
        RemoteDocumentFilesInDirectory::new(cache_directory?.join("remote-documents"))
            .file_of(None, name, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_writes_of_one_document_all_return_its_file() {
        let directory = std::env::temp_dir().join(format!(
            "actionlint-concurrent-remote-document-writes-{}",
            std::process::id()
        ));
        let files = RemoteDocumentFilesInDirectory::new(directory.clone());
        let text = "name: Setup\n";
        let returned: Vec<Option<PathBuf>> = std::thread::scope(|scope| {
            let writers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        (0..50)
                            .map(|_| {
                                files.file_of(None, "github.com/octo/setup/action.yml@v1", text)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            writers
                .into_iter()
                .flat_map(|writer| writer.join().unwrap())
                .collect()
        });
        let expected = directory.join("github.com/octo/setup/v1/action.yml");
        let failed = returned
            .iter()
            .filter(|path| path.as_ref() != Some(&expected))
            .count();
        std::fs::remove_dir_all(&directory).unwrap();
        similar_asserts::assert_eq!(actual: failed, expected: 0);
    }

    fn directory_for_this_test(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("actionlint-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        directory
    }

    #[test]
    fn a_document_is_written_when_its_file_is_missing_or_holds_another_text() {
        let directory = directory_for_this_test("remote-document-with-another-text");
        let files = RemoteDocumentFilesInDirectory::new(directory.clone());
        let text = "name: Setup\n";
        let write = || files.file_of(None, "github.com/octo/setup/action.yml@v1", text);
        let file = directory.join("github.com/octo/setup/v1/action.yml");
        let written_text = || std::fs::read_to_string(&file).ok();
        let written_at = || {
            std::fs::metadata(&file)
                .and_then(|metadata| metadata.modified())
                .ok()
        };
        similar_asserts::assert_eq!(actual: write(), expected: Some(file.clone()));
        similar_asserts::assert_eq!(actual: written_text(), expected: Some(text.to_owned()));
        let first_written_at = written_at();
        write();
        similar_asserts::assert_eq!(actual: written_at(), expected: first_written_at);
        std::fs::write(&file, "changed").unwrap();
        write();
        similar_asserts::assert_eq!(actual: written_text(), expected: Some(text.to_owned()));
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_document_of_a_project_is_written_below_its_cache_directory_and_nowhere_without_one() {
        let cache = directory_for_this_test("remote-document-below-the-project-cache");
        let file_in = |cache_directory: Option<&Path>| {
            RemoteDocumentFilesBelowTheProjectCache.file_of(
                cache_directory,
                "github.com/octo/setup/action.yml@v1",
                "name: Setup\n",
            )
        };
        let file = cache.join("remote-documents/github.com/octo/setup/v1/action.yml");
        similar_asserts::assert_eq!(
            actual: [file_in(Some(&cache)), file_in(None)],
            expected: [Some(file.clone()), None]
        );
        similar_asserts::assert_eq!(
            actual: std::fs::read_to_string(&file).ok(),
            expected: Some("name: Setup\n".to_owned())
        );
        std::fs::remove_dir_all(&cache).ok();
    }

    #[test]
    fn a_remote_document_name_becomes_a_path_by_repository_ref_and_file_and_others_have_none() {
        let path_of = |name: &str| {
            relative_path_of(name).map(|path| path.to_string_lossy().replace('\\', "/"))
        };
        similar_asserts::assert_eq!(
            actual: [
                path_of("github.com/octo/setup/action.yml@v1"),
                path_of("github.com/octo/setup/sub/action.yml@release/2%"),
                path_of("github.com/octo/setup/../action.yml@v1"),
                path_of("github.com/octo/setup/action.yml@.."),
                path_of("github.com/octo/setup@v1"),
                path_of("github.com/octo/setup/action.yml"),
            ],
            expected: [
                Some("github.com/octo/setup/v1/action.yml".to_owned()),
                Some("github.com/octo/setup/release%2F2%25/sub/action.yml".to_owned()),
                None,
                None,
                None,
                None,
            ]
        );
    }
}
