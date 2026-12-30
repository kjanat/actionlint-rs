use crate::host::BearerToken;
use crate::host::CommitId;
use crate::host::CommittedFileLocation;
use crate::host::HttpClient;
use crate::host::HttpGetRequest;
use crate::host::HttpResponse;
use crate::host::HttpResponseBody;
use crate::host::RemoteFileContent;
use crate::host::RemoteRepositoryFiles;
use crate::host::RemoteRetrievalFailure;
use crate::host::RevisionResolution;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRevision;

const RAW_FILE_ORIGIN: &str = "https://raw.githubusercontent.com";
const API_ORIGIN: &str = "https://api.github.com";
const FILE_SIZE_LIMIT_IN_BYTES: u64 = 1 << 20;
const COMMIT_RESPONSE_SIZE_LIMIT_IN_BYTES: u64 = 4096;
const RAW_FILE_MEDIA_TYPE: &str = "text/plain";
/// The commits endpoint answers with the bare commit id for this media type.
///
/// - [Get a commit][get-a-commit]
///
/// [get-a-commit]: https://docs.github.com/en/rest/commits/commits#get-a-commit
const COMMIT_ID_MEDIA_TYPE: &str = "application/vnd.github.sha";
const STATUS_OK: u16 = 200;
const STATUS_NOT_FOUND: u16 = 404;
const STATUS_UNPROCESSABLE_CONTENT: u16 = 422;

pub struct GitHubRawFiles<Client: HttpClient> {
    client: Client,
    token: Option<BearerToken>,
}

impl<Client: HttpClient> GitHubRawFiles<Client> {
    pub fn new(client: Client, token: Option<BearerToken>) -> Self {
        Self { client, token }
    }

    fn get(
        &self,
        url: String,
        accepted_media_type: Option<&str>,
        body_limit_in_bytes: u64,
    ) -> Result<HttpResponse, RemoteRetrievalFailure> {
        let request = |authorization| HttpGetRequest {
            url: url.clone(),
            accepted_media_type: accepted_media_type.map(str::to_owned),
            authorization,
            body_limit_in_bytes,
        };
        let send = |request: HttpGetRequest| {
            self.client
                .get(&request)
                .map_err(|failure| RemoteRetrievalFailure::Transport {
                    detail: failure.detail,
                })
        };
        let response = send(request(self.token.clone()))?;
        if response.status == STATUS_NOT_FOUND && self.token.is_some() {
            send(request(None))
        } else {
            Ok(response)
        }
    }
}

impl<Client: HttpClient> RemoteRepositoryFiles for GitHubRawFiles<Client> {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        if let Some(commit) = CommitId::parse(&revision.git_ref) {
            return Ok(RevisionResolution::Commit(commit));
        }
        let response = self.get(
            commit_url(&revision.repository, &revision.git_ref),
            Some(COMMIT_ID_MEDIA_TYPE),
            COMMIT_RESPONSE_SIZE_LIMIT_IN_BYTES,
        )?;
        match response.status {
            STATUS_NOT_FOUND => return Ok(RevisionResolution::RevisionNotFound),
            STATUS_UNPROCESSABLE_CONTENT if missing_revision(&response.body, &revision.git_ref) => {
                return Ok(RevisionResolution::RevisionNotFound);
            }
            STATUS_OK => {}
            status => return Err(RemoteRetrievalFailure::UnexpectedStatus { status }),
        }
        let HttpResponseBody::Received(bytes) = response.body else {
            return Err(RemoteRetrievalFailure::AnswerIsNotACommitId);
        };
        std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| CommitId::parse(text.trim()))
            .map(RevisionResolution::Commit)
            .ok_or(RemoteRetrievalFailure::AnswerIsNotACommitId)
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        content_of(self.get(raw_file_url(location), None, FILE_SIZE_LIMIT_IN_BYTES)?)
    }
}

// GET /repos/actions/setup-node/commits/v8 returns this message even with the SHA media type.
// Validation errors also use HTTP 422.
fn missing_revision(body: &HttpResponseBody, git_ref: &str) -> bool {
    let HttpResponseBody::Received(bytes) = body else {
        return false;
    };
    #[derive(serde::Deserialize)]
    struct ErrorResponse {
        message: String,
    }
    serde_json::from_slice::<ErrorResponse>(bytes)
        .is_ok_and(|error| error.message == format!("No commit found for SHA: {git_ref}"))
}

fn content_of(response: HttpResponse) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
    match response.status {
        STATUS_NOT_FOUND => return Ok(RemoteFileContent::NotFound),
        STATUS_OK => {}
        status => return Err(RemoteRetrievalFailure::UnexpectedStatus { status }),
    }
    if response.media_type.as_deref() != Some(RAW_FILE_MEDIA_TYPE) {
        return Err(RemoteRetrievalFailure::UnexpectedMediaType {
            media_type: response.media_type,
        });
    }
    let HttpResponseBody::Received(bytes) = response.body else {
        return Err(RemoteRetrievalFailure::ResponseExceedsLimit);
    };
    String::from_utf8(bytes)
        .map(RemoteFileContent::Found)
        .map_err(|_| RemoteRetrievalFailure::TextIsNotUtf8)
}

fn raw_file_url(location: &CommittedFileLocation) -> String {
    let repository = &location.commit.repository;
    let segments = [
        repository.owner.as_str(),
        repository.name.as_str(),
        location.commit.commit.as_str(),
    ]
    .into_iter()
    .chain(location.path.split('/'));
    url_of(RAW_FILE_ORIGIN, segments)
}

fn commit_url(repository: &RemoteRepository, git_ref: &str) -> String {
    url_of(
        API_ORIGIN,
        [
            "repos",
            repository.owner.as_str(),
            repository.name.as_str(),
            "commits",
            git_ref,
        ],
    )
}

fn url_of<'segment>(origin: &str, segments: impl IntoIterator<Item = &'segment str>) -> String {
    let mut url = String::from(origin);
    for segment in segments {
        url.push('/');
        url.push_str(&escape_path_segment(segment));
    }
    url
}

/// RFC 3986 lists the characters that a path segment holds without escaping.
///
/// - [RFC 3986, section 3.3][path-segment]
///
/// [path-segment]: https://www.rfc-editor.org/rfc/rfc3986#section-3.3
fn escape_path_segment(segment: &str) -> String {
    let mut escaped = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }
    escaped
}
