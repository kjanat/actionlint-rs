use std::path::Path;
use std::sync::{Arc, Mutex};

use actionlint::RemoteRepositoryFiles;
use actionlint_host_interfaces::{
    CommitId, CommittedFileLocation, RemoteFileContent, RemoteRetrievalFailure, RemoteRevision,
    RevisionResolution, SystemClock,
};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy,
};
use indoc::indoc;

use crate::{Editor, publication, publications};

const WORKFLOW: &str = ".github/workflows/ci.yml";
const FULL_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct CountingGitHub {
    requests: Arc<Mutex<Vec<String>>>,
}

impl RemoteRepositoryFiles for CountingGitHub {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        self.requests.lock().unwrap().push(format!(
            "resolve {}/{}@{}",
            revision.repository.owner, revision.repository.name, revision.git_ref
        ));
        Ok(RevisionResolution::Commit(
            CommitId::parse(&"c".repeat(40)).unwrap(),
        ))
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        self.requests
            .lock()
            .unwrap()
            .push(format!("fetch {location}"));
        Ok(if location.path == "action.yml" {
            RemoteFileContent::Found(
                indoc! {r#"
                    name: remote
                    description: remote
                    runs:
                      using: node24
                      main: index.js
                "#}
                .to_owned(),
            )
        } else {
            RemoteFileContent::NotFound
        })
    }
}

#[test]
fn repeated_analyses_over_one_cache_directory_send_each_remote_request_once() {
    let cache_directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "language-server-session-remote-request-count-{}",
        std::process::id()
    ));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let counted = Arc::clone(&requests);
    let directory = cache_directory.clone();
    let workflow = format!(
        indoc! {r#"
            on: push
            permissions: {{}}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
                  - uses: actions/setup-node@{}
                  - if: startsWith('refs/tags/', github.ref)
                    run: echo tag
        "#},
        FULL_COMMIT
    );
    let mut editor = Editor::in_workspace();
    editor.remote_files = Box::new(move |_policy, _directory| {
        Box::new(CachedRemoteRepositoryFiles::new(
            CountingGitHub {
                requests: Arc::clone(&counted),
            },
            SystemClock,
            &directory,
            RemoteFileCachePolicy {
                network_access: NetworkAccess::Online,
                named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
            },
        ))
    });
    editor.open(WORKFLOW, 1, &workflow);
    let mut published = vec![publications(&editor.analyze())];
    let requests_of_the_first_analysis = requests.lock().unwrap().clone();
    for version in 2..=4 {
        editor.replace_text(WORKFLOW, version, &format!("{workflow}# edit {version}\n"));
        published.push(publications(&editor.analyze()));
    }
    let requests_of_all_analyses = requests.lock().unwrap().clone();
    std::fs::remove_dir_all(&cache_directory).unwrap();
    let swapped_arguments: &[&str] = &["literal-searched-for-computed-affix"];
    similar_asserts::assert_eq!(
        actual: published,
        expected: (1..=4)
            .map(|version| vec![publication(WORKFLOW, Some(version), swapped_arguments)])
            .collect::<Vec<_>>()
    );
    similar_asserts::assert_eq!(
        actual: requests_of_the_first_analysis.clone(),
        expected: vec![
            "resolve actions/checkout@v4".to_owned(),
            format!(
                "fetch github.com/actions/checkout/action.yml@{}",
                "c".repeat(40)
            ),
            format!("fetch github.com/actions/setup-node/action.yml@{FULL_COMMIT}"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: requests_of_all_analyses,
        expected: requests_of_the_first_analysis
    );
}
