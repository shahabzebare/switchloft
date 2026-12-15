//! Shared by the send, people and presence tests: one client against a
//! wiremock server that gives every request the same answer.

use serde_json::Value;
use waha_api::{ClientConfig, Url, WahaClient};
use waha_types::ChatId;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

/// One request as the server received it. The path and query are the raw
/// text, so `%40` stays `%40`.
#[derive(Debug, PartialEq)]
pub struct Sent {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    /// `None` when the request had no body.
    pub body: Option<Value>,
}

impl Sent {
    /// The expected request `method target`, where `target` can hold a query.
    pub fn new(method: &str, target: &str, body: Option<Value>) -> Self {
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path, Some(query.to_owned())),
            None => (target, None),
        };
        Self {
            method: method.to_owned(),
            path: path.to_owned(),
            query,
            body,
        }
    }
}

pub struct Server {
    mock: MockServer,
    pub client: WahaClient,
}

impl Server {
    /// A server that answers `response` to every request.
    pub async fn answering(response: ResponseTemplate) -> Self {
        let mock = MockServer::start().await;
        Mock::given(any()).respond_with(response).mount(&mock).await;
        let base = Url::parse(&mock.uri()).expect("the mock's URL parses");
        let client = WahaClient::new(ClientConfig::new(base)).expect("client builds");
        Self { mock, client }
    }

    /// Every request so far, in order.
    pub async fn requests(&self) -> Vec<Sent> {
        let received = self.mock.received_requests().await;
        received
            .expect("request recording is on")
            .iter()
            .map(|request| Sent {
                method: request.method.to_string(),
                path: request.url.path().to_owned(),
                query: request.url.query().map(str::to_owned),
                body: (!request.body.is_empty())
                    .then(|| request.body_json().expect("the body is JSON")),
            })
            .collect()
    }
}

pub fn chat(id: &str) -> ChatId {
    ChatId::parse(id).expect("chat id parses")
}
