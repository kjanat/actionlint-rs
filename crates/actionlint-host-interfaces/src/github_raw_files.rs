use crate::http_client::{BearerToken, HttpClient, HttpGetRequest, HttpResponse, HttpResponseBody};
use crate::remote_repository_files::{
    RemoteFileContent, RemoteFileLocation, RemoteRepositoryFiles, RemoteRetrievalFailure,
};

const RAW_FILE_ORIGIN: &str = "https://raw.githubusercontent.com";
const FILE_SIZE_LIMIT_IN_BYTES: u64 = 1 << 20;
const RAW_FILE_MEDIA_TYPE: &str = "text/plain";
const STATUS_OK: u16 = 200;
const STATUS_NOT_FOUND: u16 = 404;
const TOKEN_VARIABLES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

pub fn github_token_from_environment(
    read_variable: impl Fn(&str) -> Option<String>,
) -> Option<BearerToken> {
    TOKEN_VARIABLES
        .iter()
        .find_map(|name| read_variable(name).and_then(BearerToken::new))
}

pub struct GitHubRawFiles<Client: HttpClient> {
    client: Client,
    token: Option<BearerToken>,
}

impl<Client: HttpClient> GitHubRawFiles<Client> {
    pub fn new(client: Client, token: Option<BearerToken>) -> Self {
        Self { client, token }
    }

    fn request(
        &self,
        location: &RemoteFileLocation,
        authorization: Option<BearerToken>,
    ) -> Result<HttpResponse, RemoteRetrievalFailure> {
        self.client
            .get(&HttpGetRequest {
                url: raw_file_url(location),
                authorization,
                body_limit_in_bytes: FILE_SIZE_LIMIT_IN_BYTES,
            })
            .map_err(|failure| RemoteRetrievalFailure::Transport {
                detail: failure.detail,
            })
    }
}

impl<Client: HttpClient> RemoteRepositoryFiles for GitHubRawFiles<Client> {
    fn fetch_file(
        &self,
        location: &RemoteFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        let response = self.request(location, self.token.clone())?;
        let response = if response.status == STATUS_NOT_FOUND && self.token.is_some() {
            self.request(location, None)?
        } else {
            response
        };
        content_of(response)
    }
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

fn raw_file_url(location: &RemoteFileLocation) -> String {
    let repository = &location.revision.repository;
    let mut url = String::from(RAW_FILE_ORIGIN);
    let segments = [repository.owner.as_str(), repository.name.as_str()]
        .into_iter()
        .chain(location.revision.git_ref.split('/'))
        .chain(location.path.split('/'));
    for segment in segments {
        url.push('/');
        url.push_str(&escaped_path_segment(segment));
    }
    url
}

// https://www.rfc-editor.org/rfc/rfc3986#section-3.3 lists the characters a path segment holds without escaping.
fn escaped_path_segment(segment: &str) -> String {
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
