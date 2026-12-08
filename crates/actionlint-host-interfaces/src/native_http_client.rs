use std::time::Duration;

use ureq::Agent;
use ureq::http::header::{AUTHORIZATION, CONTENT_TYPE};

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
        if let Some(token) = &request.authorization {
            builder = builder.header(AUTHORIZATION, format!("Bearer {}", token.reveal()));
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
    fn media_types_drop_their_parameters_and_case() {
        assert_eq!(media_type_of("Text/Plain; charset=utf-8"), "text/plain");
        assert_eq!(media_type_of("text/yaml"), "text/yaml");
    }
}
