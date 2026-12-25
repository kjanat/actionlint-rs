use std::error::Error;
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub struct BearerToken(String);

impl BearerToken {
    pub fn new(token: impl Into<String>) -> Option<Self> {
        let token = token.into();
        (!token.is_empty()).then_some(Self(token))
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for BearerToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BearerToken(<redacted>)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpGetRequest {
    pub url: String,
    pub accepted_media_type: Option<String>,
    pub authorization: Option<BearerToken>,
    pub body_limit_in_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpResponseBody {
    Received(Vec<u8>),
    ExceedsLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub media_type: Option<String>,
    pub body: HttpResponseBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpFailure {
    pub detail: String,
}

impl fmt::Display for HttpFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.detail)
    }
}

impl Error for HttpFailure {}

pub trait HttpClient {
    fn get(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure>;
}
