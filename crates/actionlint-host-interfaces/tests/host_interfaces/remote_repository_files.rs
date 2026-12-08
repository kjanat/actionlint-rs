use std::cell::RefCell;
use std::time::SystemTime;

use actionlint_host_interfaces::{
    BearerToken, Clock, GitHubRawFiles, HttpClient, HttpFailure, HttpGetRequest, HttpResponse,
    HttpResponseBody, InMemoryRemoteRepositoryFiles, RemoteFileContent, RemoteFileLocation,
    RemoteRepository, RemoteRepositoryFiles, RemoteRepositoryHost, RemoteRetrievalFailure,
    RemoteRevision, SystemClock, github_token_from_environment,
};

fn location(owner: &str, repository: &str, git_ref: &str, path: &str) -> RemoteFileLocation {
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: repository.to_owned(),
            },
            git_ref: git_ref.to_owned(),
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
    let result = GitHubRawFiles::new(&client, token).fetch_file(&location(
        "octo",
        "act",
        "v1",
        "action.yml",
    ));
    let requests = client.requests.borrow().clone();
    (result, requests)
}

#[test]
fn raw_files_come_from_raw_githubusercontent_with_escaped_segments() {
    let client = RecordedClient::answering(vec![text(200, "name: n\n")]);
    let result = GitHubRawFiles::new(&client, None).fetch_file(&location(
        "octo",
        "act",
        "feature/a b",
        "dir/ü %.yml",
    ));
    assert_eq!(result, Ok(RemoteFileContent::Found("name: n\n".to_owned())));
    assert_eq!(
        client.requests.borrow()[0],
        HttpGetRequest {
            url: "https://raw.githubusercontent.com/octo/act/feature/a%20b/dir/%C3%BC%20%25.yml"
                .to_owned(),
            authorization: None,
            body_limit_in_bytes: 1 << 20,
        }
    );
}

#[test]
fn a_not_found_answer_with_a_token_is_retried_without_it() {
    let token = BearerToken::new("secret");
    let (result, requests) = fetched(vec![text(404, ""), text(200, "public")], token.clone());
    assert_eq!(result, Ok(RemoteFileContent::Found("public".to_owned())));
    let authorizations: Vec<Option<BearerToken>> = requests
        .into_iter()
        .map(|request| request.authorization)
        .collect();
    assert_eq!(authorizations, [token, None]);
    let (result, requests) = fetched(vec![text(404, "")], None);
    assert_eq!(result, Ok(RemoteFileContent::NotFound));
    assert_eq!(requests.len(), 1);
}

#[test]
fn unexpected_answers_are_typed_failures() {
    assert_eq!(
        fetched(vec![text(503, "")], None).0,
        Err(RemoteRetrievalFailure::UnexpectedStatus { status: 503 })
    );
    assert_eq!(
        fetched(
            vec![response(
                200,
                Some("text/html"),
                HttpResponseBody::Received(Vec::new())
            )],
            None
        )
        .0,
        Err(RemoteRetrievalFailure::UnexpectedMediaType {
            media_type: Some("text/html".to_owned())
        })
    );
    assert_eq!(
        fetched(
            vec![response(
                200,
                Some("text/plain"),
                HttpResponseBody::ExceedsLimit
            )],
            None
        )
        .0,
        Err(RemoteRetrievalFailure::ResponseExceedsLimit)
    );
    assert_eq!(
        fetched(
            vec![response(
                200,
                Some("text/plain"),
                HttpResponseBody::Received(vec![0xff])
            )],
            None
        )
        .0,
        Err(RemoteRetrievalFailure::TextIsNotUtf8)
    );
    assert_eq!(
        fetched(
            vec![Err(HttpFailure {
                detail: "dns".to_owned()
            })],
            None
        )
        .0,
        Err(RemoteRetrievalFailure::Transport {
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
        RemoteRetrievalFailure::NotCachedWhileOffline,
        RemoteRetrievalFailure::Cache {
            detail: "read-only".to_owned(),
        },
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(
        descriptions,
        [
            "the request failed: dns",
            "the server answered with status 500",
            "the server answered without a media type",
            "the server answered with media type text/html",
            "the file is larger than the size limit",
            "the file is not UTF-8 text",
            "the file is not in the cache and the check runs offline",
            "the cache failed: read-only",
        ]
    );
    assert_eq!(
        HttpFailure {
            detail: "timeout".to_owned()
        }
        .to_string(),
        "timeout"
    );
    assert_eq!(
        location("octo", "act", "v1", "sub/action.yml").to_string(),
        "github.com/octo/act/sub/action.yml@v1"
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
    assert_eq!(
        github_token_from_environment(environment("first", "second")),
        BearerToken::new("first")
    );
    assert_eq!(
        github_token_from_environment(environment("", "second")),
        BearerToken::new("second")
    );
    assert_eq!(github_token_from_environment(environment("", "")), None);
    assert_eq!(github_token_from_environment(|_| None), None);
    let token = BearerToken::new("secret").unwrap();
    assert_eq!(format!("{token:?}"), "BearerToken(<redacted>)");
    assert_eq!(token.reveal(), "secret");
}

#[test]
fn the_in_memory_remote_records_fetches_and_compares_repositories_without_case() {
    let remote = InMemoryRemoteRepositoryFiles::new()
        .with_file(&location("Octo", "Act", "v1", "action.yml"), "text")
        .with_failure(
            &location("octo", "act", "v2", "action.yml"),
            RemoteRetrievalFailure::TextIsNotUtf8,
        );
    assert_eq!(
        remote.fetch_file(&location("octo", "act", "v1", "action.yml")),
        Ok(RemoteFileContent::Found("text".to_owned()))
    );
    assert_eq!(
        remote.fetch_file(&location("octo", "act", "v2", "action.yml")),
        Err(RemoteRetrievalFailure::TextIsNotUtf8)
    );
    assert_eq!(
        remote.fetch_file(&location("octo", "act", "V1", "action.yml")),
        Ok(RemoteFileContent::NotFound)
    );
    assert_eq!(remote.fetches().len(), 3);
}

#[test]
fn the_system_clock_reads_the_current_time() {
    let before = SystemTime::now();
    assert!(SystemClock.now() >= before);
}
