use std::path::PathBuf;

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

pub struct RemoteDocumentFilesInDirectory {
    directory: PathBuf,
}

impl RemoteDocumentFilesInDirectory {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }
}

impl RemoteDocumentFiles for RemoteDocumentFilesInDirectory {
    fn file_of(&self, name: &str, text: &str) -> Option<PathBuf> {
        let path = self.directory.join(relative_path_of(name)?);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
            std::fs::create_dir_all(path.parent()?).ok()?;
            let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&temporary, text).ok()?;
            std::fs::rename(&temporary, &path).ok()?;
        }
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
