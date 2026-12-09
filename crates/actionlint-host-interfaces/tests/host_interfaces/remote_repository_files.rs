use std::cell::RefCell;
use std::time::SystemTime;

use actionlint_host_interfaces::{
    BearerToken, Clock, CommitId, CommittedFileLocation, GitHubRawFiles, HttpClient, HttpFailure,
    HttpGetRequest, HttpResponse, HttpResponseBody, InMemoryRemoteRepositoryFiles, RemoteCommit,
    RemoteFileContent, RemoteFileLocation, RemoteRepository, RemoteRepositoryFiles,
    RemoteRepositoryHost, RemoteRetrievalFailure, RemoteRevision, RevisionResolution, SystemClock,
    github_token_from_environment,
};

const COMMIT: &str = "3d3c42e5aac5ba805825da76410c181273ba90b1";

fn repository(owner: &str, name: &str) -> RemoteRepository {
    RemoteRepository {
        host: RemoteRepositoryHost::GitHubDotCom,
        owner: owner.to_owned(),
        name: name.to_owned(),
    }
}

fn revision(owner: &str, name: &str, git_ref: &str) -> RemoteRevision {
    RemoteRevision {
        repository: repository(owner, name),
        git_ref: git_ref.to_owned(),
    }
}

fn location(owner: &str, name: &str, git_ref: &str, path: &str) -> RemoteFileLocation {
    RemoteFileLocation {
        revision: revision(owner, name, git_ref),
        path: path.to_owned(),
    }
}

fn commit(text: &str) -> CommitId {
    CommitId::parse(text).unwrap()
}

fn committed(owner: &str, name: &str, commit_id: &str, path: &str) -> CommittedFileLocation {
    CommittedFileLocation {
        commit: RemoteCommit {
            repository: repository(owner, name),
            commit: commit(commit_id),
        },
        path: path.to_owned(),
    }
}

struct RecordedClient {
    responses: RefCell<Vec<Result<HttpResponse, HttpFailure>>>,
    requests: RefCell<Vec<HttpGetRequest>>,
}

impl RecordedClient {
    fn answering(responses: Vec<Result<HttpResponse, HttpFailure>>) -> Self {
        Self {
            responses: RefCell::new(responses),
            requests: RefCell::new(Vec::new()),
        }
    }
}

impl HttpClient for &RecordedClient {
    fn get(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
        self.requests.borrow_mut().push(request.clone());
        self.responses.borrow_mut().remove(0)
    }
}

fn response(
    status: u16,
    media_type: Option<&str>,
    body: HttpResponseBody,
) -> Result<HttpResponse, HttpFailure> {
    Ok(HttpResponse {
        status,
        media_type: media_type.map(str::to_owned),
        body,
    })
}

fn text(status: u16, body: &str) -> Result<HttpResponse, HttpFailure> {
    response(
        status,
        Some("text/plain"),
        HttpResponseBody::Received(body.as_bytes().to_vec()),
    )
}

fn fetched(
    responses: Vec<Result<HttpResponse, HttpFailure>>,
    token: Option<BearerToken>,
) -> (
    Result<RemoteFileContent, RemoteRetrievalFailure>,
    Vec<HttpGetRequest>,
) {
    let client = RecordedClient::answering(responses);
    let result = GitHubRawFiles::new(&client, token).fetch_file(&committed(
        "octo",
        "act",
        COMMIT,
        "action.yml",
    ));
    let requests = client.requests.borrow().clone();
    (result, requests)
}

#[test]
fn raw_files_come_from_raw_githubusercontent_at_a_commit_with_escaped_segments() {
    let client = RecordedClient::answering(vec![text(200, "name: n\n")]);
    let result = GitHubRawFiles::new(&client, None).fetch_file(&committed(
        "octo",
        "act",
        &COMMIT.to_ascii_uppercase(),
        "dir/ü %.yml",
    ));
    similar_asserts::assert_eq!(actual: result, expected: Ok(RemoteFileContent::Found("name: n\n".to_owned())));
    similar_asserts::assert_eq!(
        actual: client.requests.borrow()[0],
        expected: HttpGetRequest {
            url: format!(
                "https://raw.githubusercontent.com/octo/act/{COMMIT}/dir/%C3%BC%20%25.yml"
            ),
            accepted_media_type: None,
            authorization: None,
            body_limit_in_bytes: 1 << 20,
        }
    );
}

fn resolved(
    responses: Vec<Result<HttpResponse, HttpFailure>>,
    token: Option<BearerToken>,
    git_ref: &str,
) -> (
    Result<RevisionResolution, RemoteRetrievalFailure>,
    Vec<HttpGetRequest>,
) {
    let client = RecordedClient::answering(responses);
    let result =
        GitHubRawFiles::new(&client, token).resolve_revision(&revision("octo", "act", git_ref));
    let requests = client.requests.borrow().clone();
    (result, requests)
}

fn commit_answer(status: u16, body: &str) -> Result<HttpResponse, HttpFailure> {
    response(
        status,
        Some("application/vnd.github.sha"),
        HttpResponseBody::Received(body.as_bytes().to_vec()),
    )
}

#[test]
fn a_revision_resolves_through_the_commits_endpoint_with_the_ref_in_one_segment() {
    let (result, requests) = resolved(
        vec![commit_answer(200, &format!("{COMMIT}\n"))],
        None,
        "feature/a b",
    );
    similar_asserts::assert_eq!(actual: result, expected: Ok(RevisionResolution::Commit(commit(COMMIT))));
    similar_asserts::assert_eq!(
        actual: requests,
        expected: [HttpGetRequest {
            url: "https://api.github.com/repos/octo/act/commits/feature%2Fa%20b".to_owned(),
            accepted_media_type: Some("application/vnd.github.sha".to_owned()),
            authorization: None,
            body_limit_in_bytes: 256,
        }]
    );
    let (feature, _) = resolved(vec![commit_answer(404, "")], None, "feature");
    similar_asserts::assert_eq!(actual: feature, expected: Ok(RevisionResolution::RevisionNotFound));
}

#[test]
fn a_full_commit_id_resolves_without_a_request() {
    let (result, requests) = resolved(Vec::new(), None, &COMMIT.to_ascii_uppercase());
    similar_asserts::assert_eq!(actual: result, expected: Ok(RevisionResolution::Commit(commit(COMMIT))));
    similar_asserts::assert_eq!(actual: requests, expected: []);
}

#[test]
fn a_revision_answer_is_checked_and_a_not_found_answer_with_a_token_is_retried() {
    let token = BearerToken::new("secret");
    let (result, requests) = resolved(
        vec![commit_answer(404, ""), commit_answer(200, COMMIT)],
        token.clone(),
        "v1",
    );
    similar_asserts::assert_eq!(actual: result, expected: Ok(RevisionResolution::Commit(commit(COMMIT))));
    let authorizations: Vec<Option<BearerToken>> = requests
        .into_iter()
        .map(|request| request.authorization)
        .collect();
    similar_asserts::assert_eq!(actual: authorizations, expected: [token, None]);
    similar_asserts::assert_eq!(
        actual: resolved(vec![commit_answer(422, "")], None, "v1").0,
        expected: Ok(RevisionResolution::RevisionNotFound)
    );
    similar_asserts::assert_eq!(
        actual: resolved(vec![commit_answer(500, "")], None, "v1").0,
        expected: Err(RemoteRetrievalFailure::UnexpectedStatus { status: 500 })
    );
    similar_asserts::assert_eq!(
        actual: resolved(vec![commit_answer(200, "main")], None, "v1").0,
        expected: Err(RemoteRetrievalFailure::AnswerIsNotACommitId)
    );
    similar_asserts::assert_eq!(
        actual: resolved(
            vec![response(
                200,
                None,
                HttpResponseBody::Received(vec![0xff; 40])
            )],
            None,
            "v1"
        )
        .0,
        expected: Err(RemoteRetrievalFailure::AnswerIsNotACommitId)
    );
    similar_asserts::assert_eq!(
        actual: resolved(
            vec![response(200, None, HttpResponseBody::ExceedsLimit)],
            None,
            "v1"
        )
        .0,
        expected: Err(RemoteRetrievalFailure::AnswerIsNotACommitId)
    );
    similar_asserts::assert_eq!(
        actual: resolved(
            vec![Err(HttpFailure {
                detail: "dns".to_owned()
            })],
            None,
            "v1"
        )
        .0,
        expected: Err(RemoteRetrievalFailure::Transport {
            detail: "dns".to_owned()
        })
    );
}

#[test]
fn commit_ids_are_40_or_64_hexadecimal_digits_in_lower_case() {
    let parsed = |text: &str| CommitId::parse(text).map(|commit| commit.as_str().to_owned());
    similar_asserts::assert_eq!(
        actual: [
            parsed(&"A".repeat(40)),
            parsed(&"f".repeat(64)),
            parsed(&"a".repeat(39)),
            parsed(&"g".repeat(40)),
            parsed("v4"),
        ],
        expected: [Some("a".repeat(40)), Some("f".repeat(64)), None, None, None]
    );
    similar_asserts::assert_eq!(
        actual: committed("octo", "act", COMMIT, "sub/action.yml").to_string(),
        expected: format!("github.com/octo/act/sub/action.yml@{COMMIT}")
    );
}

#[test]
fn a_not_found_answer_with_a_token_is_retried_without_it() {
    let token = BearerToken::new("secret");
    let (result, requests) = fetched(vec![text(404, ""), text(200, "public")], token.clone());
    similar_asserts::assert_eq!(actual: result, expected: Ok(RemoteFileContent::Found("public".to_owned())));
    let authorizations: Vec<Option<BearerToken>> = requests
        .into_iter()
        .map(|request| request.authorization)
        .collect();
    similar_asserts::assert_eq!(actual: authorizations, expected: [token, None]);
    let (result, requests) = fetched(vec![text(404, "")], None);
    similar_asserts::assert_eq!(actual: result, expected: Ok(RemoteFileContent::NotFound));
    similar_asserts::assert_eq!(actual: requests.len(), expected: 1);
}

#[test]
fn unexpected_answers_are_typed_failures() {
    similar_asserts::assert_eq!(
        actual: fetched(vec![text(503, "")], None).0,
        expected: Err(RemoteRetrievalFailure::UnexpectedStatus { status: 503 })
    );
    similar_asserts::assert_eq!(
        actual: fetched(
            vec![response(
                200,
                Some("text/html"),
                HttpResponseBody::Received(Vec::new())
            )],
            None
        )
        .0,
        expected: Err(RemoteRetrievalFailure::UnexpectedMediaType {
            media_type: Some("text/html".to_owned())
        })
    );
    similar_asserts::assert_eq!(
        actual: fetched(
            vec![response(
                200,
                Some("text/plain"),
                HttpResponseBody::ExceedsLimit
            )],
            None
        )
        .0,
        expected: Err(RemoteRetrievalFailure::ResponseExceedsLimit)
    );
    similar_asserts::assert_eq!(
        actual: fetched(
            vec![response(
                200,
                Some("text/plain"),
                HttpResponseBody::Received(vec![0xff])
            )],
            None
        )
        .0,
        expected: Err(RemoteRetrievalFailure::TextIsNotUtf8)
    );
    similar_asserts::assert_eq!(
        actual: fetched(
            vec![Err(HttpFailure {
                detail: "dns".to_owned()
            })],
            None
        )
        .0,
        expected: Err(RemoteRetrievalFailure::Transport {
            detail: "dns".to_owned()
        })
    );
}

#[test]
fn failures_describe_themselves() {
    let descriptions: Vec<String> = [
        RemoteRetrievalFailure::Transport {
            detail: "dns".to_owned(),
        },
        RemoteRetrievalFailure::UnexpectedStatus { status: 500 },
        RemoteRetrievalFailure::UnexpectedMediaType { media_type: None },
        RemoteRetrievalFailure::UnexpectedMediaType {
            media_type: Some("text/html".to_owned()),
        },
        RemoteRetrievalFailure::ResponseExceedsLimit,
        RemoteRetrievalFailure::TextIsNotUtf8,
        RemoteRetrievalFailure::AnswerIsNotACommitId,
        RemoteRetrievalFailure::NotCachedWhileOffline,
        RemoteRetrievalFailure::Cache {
            detail: "read-only".to_owned(),
        },
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    similar_asserts::assert_eq!(
        actual: descriptions,
        expected: [
            "the request failed: dns",
            "the server answered with status 500",
            "the server answered without a media type",
            "the server answered with media type text/html",
            "the file is larger than the size limit",
            "the file is not UTF-8 text",
            "the server answered with an invalid commit id",
            "the file is not in the cache and the check runs offline",
            "the cache failed: read-only",
        ]
    );
    similar_asserts::assert_eq!(
        actual: HttpFailure {
            detail: "timeout".to_owned()
        }
        .to_string(),
        expected: "timeout"
    );
    similar_asserts::assert_eq!(
        actual: location("octo", "act", "v1", "sub/action.yml").to_string(),
        expected: "github.com/octo/act/sub/action.yml@v1"
    );
}

#[test]
fn tokens_come_from_gh_token_then_github_token_and_never_print() {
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
    let token = BearerToken::new("secret").unwrap();
    similar_asserts::assert_eq!(actual: format!("{token:?}"), expected: "BearerToken(<redacted>)");
    similar_asserts::assert_eq!(actual: token.reveal(), expected: "secret");
}

fn resolved_commit(remote: &InMemoryRemoteRepositoryFiles, git_ref: &str) -> RevisionResolution {
    remote
        .resolve_revision(&revision("octo", "act", git_ref))
        .unwrap()
}

#[test]
fn the_in_memory_remote_pins_refs_records_fetches_and_compares_repositories_without_case() {
    let moved = "b".repeat(40);
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(&location("Octo", "Act", "v1", "action.yml"), "text")
        .with_failure(
            &location("octo", "act", "v2", "action.yml"),
            RemoteRetrievalFailure::TextIsNotUtf8,
        )
        .with_revision(&revision("octo", "act", "v3"), commit(&moved))
        .with_file_at_commit(&committed("octo", "act", &moved, "action.yml"), "moved");
    let RevisionResolution::Commit(v1) = resolved_commit(&remote, "v1") else {
        panic!("v1 resolves");
    };
    let RevisionResolution::Commit(v2) = resolved_commit(&remote, "v2") else {
        panic!("v2 resolves");
    };
    assert_ne!(v1, v2);
    similar_asserts::assert_eq!(
        actual: resolved_commit(&remote, "v3"),
        expected: RevisionResolution::Commit(commit(&moved))
    );
    similar_asserts::assert_eq!(
        actual: resolved_commit(&remote, "V1"),
        expected: RevisionResolution::RevisionNotFound
    );
    similar_asserts::assert_eq!(
        actual: resolved_commit(&remote, COMMIT),
        expected: RevisionResolution::Commit(commit(COMMIT))
    );
    similar_asserts::assert_eq!(actual: remote.resolutions().len(), expected: 5);
    similar_asserts::assert_eq!(
        actual: remote.fetch_file(&committed("octo", "act", v1.as_str(), "action.yml")),
        expected: Ok(RemoteFileContent::Found("text".to_owned()))
    );
    similar_asserts::assert_eq!(
        actual: remote.fetch_file(&committed("octo", "act", v2.as_str(), "action.yml")),
        expected: Err(RemoteRetrievalFailure::TextIsNotUtf8)
    );
    similar_asserts::assert_eq!(
        actual: remote.fetch_file(&committed("octo", "act", &moved, "action.yml")),
        expected: Ok(RemoteFileContent::Found("moved".to_owned()))
    );
    similar_asserts::assert_eq!(
        actual: remote.fetch_file(&committed("octo", "act", COMMIT, "action.yml")),
        expected: Ok(RemoteFileContent::NotFound)
    );
    similar_asserts::assert_eq!(
        actual: remote.fetches(),
        expected: [
            location("octo", "act", "v1", "action.yml"),
            location("octo", "act", "v2", "action.yml"),
            location("octo", "act", "v3", "action.yml"),
            location("octo", "act", COMMIT, "action.yml"),
        ]
    );
}

#[test]
fn the_system_clock_reads_the_current_time() {
    let before = SystemTime::now();
    assert!(SystemClock.now() >= before);
}
