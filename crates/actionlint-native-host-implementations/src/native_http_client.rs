use std::thread;
use std::time::Duration;

use actionlint_project_loading::host_ports::HttpClient;
use actionlint_project_loading::host_ports::HttpFailure;
use actionlint_project_loading::host_ports::HttpGetRequest;
use actionlint_project_loading::host_ports::HttpResponse;
use actionlint_project_loading::host_ports::HttpResponseBody;
use ureq::Agent;
use ureq::http::header::ACCEPT;
use ureq::http::header::AUTHORIZATION;
use ureq::http::header::CONTENT_TYPE;
use ureq::http::header::HeaderName;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const SERVICE_UNAVAILABLE: u16 = 503;

/// The pause before each new attempt at a request that the server answered with status 503.
const PAUSES_BEFORE_NEW_ATTEMPTS: [Duration; 2] =
    [Duration::from_millis(500), Duration::from_secs(2)];

#[derive(Debug, Clone)]
pub struct NativeHttpClient {
    agent: Agent,
}

impl NativeHttpClient {
    /// `ureq` panics at the first request when `user_agent` holds a character that no HTTP header
    /// value may hold, such as a line break.
    pub fn new(user_agent: &str) -> Self {
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(user_agent)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        Self { agent }
    }

    fn send(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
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

/// The first answer with another status than 503, or the last answer.
fn retrying_while_unavailable(
    pauses: &[Duration],
    mut send: impl FnMut() -> Result<HttpResponse, HttpFailure>,
) -> Result<HttpResponse, HttpFailure> {
    for pause in pauses {
        let answer = send();
        if !matches!(&answer, Ok(response) if response.status == SERVICE_UNAVAILABLE) {
            return answer;
        }
        thread::sleep(*pause);
    }
    send()
}

impl HttpClient for NativeHttpClient {
    fn get(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
        retrying_while_unavailable(&PAUSES_BEFORE_NEW_ATTEMPTS, || self.send(request))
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
    use ureq::config::AutoHeaderValue;

    #[test]
    fn a_client_sends_the_user_agent_of_its_caller() {
        let client = NativeHttpClient::new("pin-updater/2.1");
        let AutoHeaderValue::Provided(user_agent) = client.agent.config().user_agent() else {
            panic!("the client has no user agent of its caller");
        };
        similar_asserts::assert_eq!(actual: user_agent.as_str(), expected: "pin-updater/2.1");
    }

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
            authorization: actionlint_project_loading::host_ports::BearerToken::new("token"),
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

    fn answer(status: u16) -> Result<HttpResponse, HttpFailure> {
        Ok(HttpResponse {
            status,
            media_type: None,
            body: HttpResponseBody::Received(Vec::new()),
        })
    }

    #[test]
    fn a_request_is_sent_again_only_while_the_server_answers_with_status_503() {
        let failure = || {
            Err(HttpFailure {
                detail: "connection refused".to_owned(),
            })
        };
        let last_answer_and_unsent = |answers: Vec<Result<HttpResponse, HttpFailure>>| {
            let mut answers = answers.into_iter();
            let last = retrying_while_unavailable(&[Duration::ZERO; 2], || {
                answers.next().expect("one attempt too many")
            });
            (last, answers.count())
        };
        similar_asserts::assert_eq!(
            actual: [
                last_answer_and_unsent(vec![answer(503), answer(503), answer(200)]),
                last_answer_and_unsent(vec![answer(503), answer(404), answer(200)]),
                last_answer_and_unsent(vec![answer(503), answer(503), answer(503)]),
                last_answer_and_unsent(vec![answer(500), answer(200)]),
                last_answer_and_unsent(vec![failure(), answer(200)]),
            ],
            expected: [
                (answer(200), 0),
                (answer(404), 1),
                (answer(503), 0),
                (answer(500), 1),
                (failure(), 1),
            ]
        );
    }

    #[test]
    fn media_types_drop_their_parameters_and_case() {
        similar_asserts::assert_eq!(actual: media_type_of("Text/Plain; charset=utf-8"), expected: "text/plain");
        similar_asserts::assert_eq!(actual: media_type_of("text/yaml"), expected: "text/yaml");
    }
}
