use std::time::Duration;

use ureq::Agent;
use ureq::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderName};

use crate::http_client::{HttpClient, HttpFailure, HttpGetRequest, HttpResponse, HttpResponseBody};

const USER_AGENT: &str = concat!("actionlint/", env!("CARGO_PKG_VERSION"));
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct NativeHttpClient {
    agent: Agent,
}

impl NativeHttpClient {
    pub fn new() -> Self {
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(USER_AGENT)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        Self { agent }
    }
}

impl Default for NativeHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient for NativeHttpClient {
    fn get(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
        let mut builder = self.agent.get(&request.url);
        for (name, value) in request_headers(request) {
            builder = builder.header(name, value);
        }
        let response = builder.call().map_err(|error| HttpFailure {
            detail: error.to_string(),
        })?;
        let status = response.status().as_u16();
        let media_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(media_type_of);
        let body = match response
            .into_body()
            .with_config()
            .limit(request.body_limit_in_bytes)
            .read_to_vec()
        {
            Ok(bytes) => HttpResponseBody::Received(bytes),
            Err(ureq::Error::BodyExceedsLimit(_)) => HttpResponseBody::ExceedsLimit,
            Err(error) => {
                return Err(HttpFailure {
                    detail: error.to_string(),
                });
            }
        };
        Ok(HttpResponse {
            status,
            media_type,
            body,
        })
    }
}

fn request_headers(request: &HttpGetRequest) -> Vec<(HeaderName, String)> {
    let accept = request
        .accepted_media_type
        .iter()
        .map(|media_type| (ACCEPT, media_type.clone()));
    let authorization = request
        .authorization
        .iter()
        .map(|token| (AUTHORIZATION, format!("Bearer {}", token.reveal())));
    accept.chain(authorization).collect()
}

fn media_type_of(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_send_the_accepted_media_type_and_the_token_when_present() {
        let bare = HttpGetRequest {
            url: "https://example.com".to_owned(),
            accepted_media_type: None,
            authorization: None,
            body_limit_in_bytes: 1,
        };
        similar_asserts::assert_eq!(actual: request_headers(&bare), expected: []);
        let full = HttpGetRequest {
            accepted_media_type: Some("application/vnd.github.sha".to_owned()),
            authorization: crate::http_client::BearerToken::new("token"),
            ..bare
        };
        similar_asserts::assert_eq!(
            actual: request_headers(&full),
            expected: [
                (ACCEPT, "application/vnd.github.sha".to_owned()),
                (AUTHORIZATION, "Bearer token".to_owned()),
            ]
        );
    }

    #[test]
    fn media_types_drop_their_parameters_and_case() {
        similar_asserts::assert_eq!(actual: media_type_of("Text/Plain; charset=utf-8"), expected: "text/plain");
        similar_asserts::assert_eq!(actual: media_type_of("text/yaml"), expected: "text/yaml");
    }
}
