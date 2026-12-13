use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::remote_document_files::RemoteDocumentFiles;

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

pub(crate) fn relative_path_of(name: &str) -> Option<PathBuf> {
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

static TEMPORARY_FILES_WRITTEN: AtomicU64 = AtomicU64::new(0);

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
            std::fs::create_dir_all(path.parent()?).ok()?;
            let written = TEMPORARY_FILES_WRITTEN.fetch_add(1, Ordering::Relaxed);
            let temporary = path.with_extension(format!("{}.{written}.tmp", std::process::id()));
            std::fs::write(&temporary, text).ok()?;
            std::fs::rename(&temporary, &path).ok()?;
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
