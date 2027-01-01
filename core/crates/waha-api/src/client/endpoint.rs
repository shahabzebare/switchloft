//! The WAHA endpoints this crate calls, as data, and the requests built from
//! them (spec M1-07, R2).
//!
//! Each endpoint module declares its endpoints with [`endpoints!`] and sends
//! every request with [`WahaClient::call`]. No request can have a method, path
//! or query name that [`ENDPOINTS`] doesn't list: `call` sends nothing for an
//! endpoint that isn't in it, and `WahaClient::execute`, which takes any method
//! and path, is private to the parent module.

use std::ptr;
use std::sync::LazyLock;
use std::time::Duration;

use reqwest::Method;
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use waha_types::{Shape, WireType};

use super::{ResponseRule, Sending};
use crate::path::segment;
use crate::{ApiError, Scope, WahaClient, WhatsAppTap};

/// A query param. Names can repeat.
pub(crate) type Param = (&'static str, String);

/// One WAHA endpoint: what this crate sends to it and reads from it.
///
/// The contract test compares it with WAHA's OpenAPI document.
#[derive(Debug, Clone)]
pub struct EndpointSpec {
    /// The HTTP method.
    pub method: Method,
    /// The path as WAHA's OpenAPI document writes it, such as
    /// `/api/{session}/lids/{lid}`.
    pub path_template: &'static str,
    /// Every query param that a request can have.
    pub query: &'static [&'static str],
    /// The JSON body. `None` when no request has one.
    pub request: Option<fn() -> Shape>,
    /// The model of a successful answer. `None` when this crate keeps the
    /// answer untyped or doesn't read it.
    pub response: Option<fn() -> Shape>,
    /// Whether a request makes WAHA talk to WhatsApp.
    pub reaches_whatsapp: ReachesWhatsApp,
}

/// Whether a request makes WAHA talk to WhatsApp. Each one that does shows
/// the account online for 90 s by default, and while it is online, WhatsApp
/// sends the user's phone no notifications (research receiving §5.3,
/// gotcha 19). A [`WhatsAppTap`](crate::WhatsAppTap) hears about each of
/// them (spec M3-19, R3).
///
/// A read that WAHA always answers from what it has stored doesn't count
/// (spec M3-19, open question). One that it may answer either way, such as a
/// picture behind WAHA's 24 h cache, counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachesWhatsApp {
    /// No request does.
    Never,
    /// Every request does.
    Always,
    /// Only a request whose query sets `param` to `value`, such as a message
    /// with `downloadMedia=true`.
    WithQuery {
        /// The query param.
        param: &'static str,
        /// Its value.
        value: &'static str,
    },
}

impl EndpointSpec {
    /// An endpoint without query params, request body or response model,
    /// whose requests don't reach WhatsApp.
    pub(crate) const fn new(method: Method, path_template: &'static str) -> Self {
        Self {
            method,
            path_template,
            query: &[],
            request: None,
            response: None,
            reaches_whatsapp: ReachesWhatsApp::Never,
        }
    }

    /// Every request makes WAHA talk to WhatsApp.
    pub(crate) const fn reaches_whatsapp(mut self) -> Self {
        self.reaches_whatsapp = ReachesWhatsApp::Always;
        self
    }

    /// A request makes WAHA talk to WhatsApp when its query sets `param` to
    /// `value`.
    pub(crate) const fn reaches_whatsapp_with(
        mut self,
        param: &'static str,
        value: &'static str,
    ) -> Self {
        self.reaches_whatsapp = ReachesWhatsApp::WithQuery { param, value };
        self
    }

    /// The query params that a request can have.
    pub(crate) const fn query(mut self, names: &'static [&'static str]) -> Self {
        self.query = names;
        self
    }

    /// The type of the JSON body.
    pub(crate) const fn request<T: WireType>(mut self) -> Self {
        self.request = Some(T::shape);
        self
    }

    /// The type of a successful answer.
    pub(crate) const fn response<T: WireType>(mut self) -> Self {
        self.response = Some(T::shape);
        self
    }

    /// Whether a request with `query` makes WAHA talk to WhatsApp.
    fn reaches_whatsapp_with_query(&self, query: &[Param]) -> bool {
        match self.reaches_whatsapp {
            ReachesWhatsApp::Never => false,
            ReachesWhatsApp::Always => true,
            ReachesWhatsApp::WithQuery { param, value } => query
                .iter()
                .any(|(name, sent)| *name == param && sent == value),
        }
    }

    /// Whether `T` is the listed model. Without one, `T` must be untyped.
    fn answers_with<T: WireType>(&self) -> bool {
        self.response.map_or(Shape::Leaf, |shape| shape()) == T::shape()
    }

    /// The path with `values` for its `{…}` parts, in order, each escaped.
    /// `None` when there are too few values or too many.
    fn path(&self, values: &[&str]) -> Option<String> {
        let mut values = values.iter();
        let mut path = String::with_capacity(self.path_template.len());
        for part in self.path_template.split('/').skip(1) {
            path.push('/');
            if part.starts_with('{') {
                path.push_str(&segment(values.next()?));
            } else {
                path.push_str(part);
            }
        }
        values.next().is_none().then_some(path)
    }
}

/// Declares a module's endpoints, and its `ENDPOINTS` list with every one of
/// them.
macro_rules! endpoints {
    ($($(#[$doc:meta])* $name:ident = $spec:expr;)+) => {
        $($(#[$doc])* static $name: $crate::EndpointSpec = $spec;)+

        /// Every endpoint of this module.
        pub(crate) const ENDPOINTS: &[&$crate::EndpointSpec] = &[$(&$name),+];
    };
}
pub(crate) use endpoints;

/// Every endpoint this crate calls, each one once.
pub static ENDPOINTS: LazyLock<Vec<&'static EndpointSpec>> = LazyLock::new(|| {
    [
        crate::server::ENDPOINTS,
        crate::sessions::ENDPOINTS,
        crate::compat::ENDPOINTS,
        crate::pairing::ENDPOINTS,
        crate::chats::ENDPOINTS,
        crate::send::ENDPOINTS,
        crate::people::ENDPOINTS,
        crate::presence::ENDPOINTS,
    ]
    .concat()
});

/// One request, ready to send.
#[must_use = "nothing is sent before `send`"]
pub(crate) struct Call<'a> {
    client: &'a WahaClient,
    scope: Scope,
    endpoint: &'static EndpointSpec,
    path: String,
    query: Vec<Param>,
    body: Option<Vec<u8>>,
    rule: ResponseRule,
    /// Replaces the client's request timeout.
    timeout: Option<Duration>,
    /// Why the request can't be sent.
    problem: Option<&'static str>,
}

impl WahaClient {
    /// A request to `endpoint`, with `values` for the `{…}` parts of its
    /// path: in order, and not escaped yet.
    pub(crate) fn call(
        &self,
        endpoint: &'static EndpointSpec,
        scope: Scope,
        values: &[&str],
    ) -> Call<'_> {
        let path = endpoint.path(values);
        let problem = if !ENDPOINTS.iter().any(|listed| ptr::eq(*listed, endpoint)) {
            Some("the endpoint isn't in the list")
        } else if path.is_none() {
            Some("the endpoint's path takes another number of values")
        } else {
            None
        };
        Call {
            client: self,
            scope,
            endpoint,
            path: path.unwrap_or_default(),
            query: Vec::new(),
            body: None,
            rule: ResponseRule::Usual,
            timeout: None,
            problem,
        }
    }
}

impl Call<'_> {
    /// Adds query params, in order.
    pub(crate) fn query(mut self, params: impl IntoIterator<Item = Param>) -> Self {
        self.query.extend(params);
        if self
            .query
            .iter()
            .any(|(name, _)| !self.endpoint.query.contains(name))
        {
            self.problem = Some("the endpoint doesn't list one of the query params");
        }
        self
    }

    /// Sets the JSON body.
    pub(crate) fn body<B: Serialize + ?Sized>(mut self, body: &B) -> Self {
        match serde_json::to_vec(body) {
            Ok(json) => self.body = Some(json),
            Err(_) => self.problem = Some("the request body could not be serialized to JSON"),
        }
        self
    }

    /// For an endpoint whose response isn't the usual kind.
    pub(crate) fn rule(self, rule: ResponseRule) -> Self {
        Self { rule, ..self }
    }

    /// A timeout for this request instead of the client's.
    pub(crate) fn timeout(self, timeout: Duration) -> Self {
        Self {
            timeout: Some(timeout),
            ..self
        }
    }

    /// Sends the request and decodes the answer. Only a `GET` is ever
    /// retried.
    ///
    /// A request that reaches WhatsApp is told to the client's tap once it is
    /// over, retries and all: also when the caller stops waiting, because it
    /// may have reached WhatsApp all the same (spec M3-19, R3).
    ///
    /// # Panics
    ///
    /// In debug builds, when `T` isn't the model that the endpoint lists: the
    /// contract test checks only that one.
    pub(crate) async fn send<T: DeserializeOwned + WireType>(self) -> Result<T, ApiError> {
        debug_assert!(
            self.endpoint.answers_with::<T>(),
            "{} {}: decoded as another model than it lists",
            self.endpoint.method,
            self.endpoint.path_template
        );
        if let Some(reason) = self.problem {
            return Err(ApiError::InvalidRequest { reason });
        }
        let _heard = self.heard();
        self.client
            .execute(
                self.scope,
                self.endpoint.method.clone(),
                &self.path,
                &self.query,
                self.body,
                Sending {
                    rule: self.rule,
                    timeout: self.timeout,
                },
            )
            .await
    }

    /// What tells the tap about this request when it is dropped, if the
    /// request reaches WhatsApp and the client has a tap. Only a session's
    /// request has a session to name.
    fn heard(&self) -> Option<Heard> {
        let tap = self.client.tap()?.clone();
        let Scope::Session(session) = &self.scope else {
            return None;
        };
        self.endpoint
            .reaches_whatsapp_with_query(&self.query)
            .then(|| Heard {
                tap,
                session: session.clone(),
                endpoint: self.endpoint,
            })
    }

    /// [`Self::send`] for an endpoint whose 2xx means that it worked,
    /// whatever the body: WAHA documents none, or none that this crate needs.
    pub(crate) async fn send_ignoring_body(self) -> Result<(), ApiError> {
        match self.send().await {
            // `Decode` only comes from a 2xx, here one that isn't JSON.
            Ok(IgnoredAny) | Err(ApiError::Decode { .. }) => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// Tells the tap about a request when it is dropped: once the request is
/// over, or when its caller stops waiting.
struct Heard {
    tap: WhatsAppTap,
    session: String,
    endpoint: &'static EndpointSpec,
}

impl Drop for Heard {
    fn drop(&mut self) {
        self.tap.hear(&self.session, self.endpoint);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    static LIDS: EndpointSpec =
        EndpointSpec::new(Method::GET, "/api/{session}/lids/{lid}").query(&["limit"]);

    #[test]
    fn path_puts_escaped_values_in_the_template() {
        assert_eq!(
            LIDS.path(&["my session", "1@lid"]).as_deref(),
            Some("/api/my%20session/lids/1%40lid")
        );
        let ping = EndpointSpec::new(Method::GET, "/ping");
        assert_eq!(ping.path(&[]).as_deref(), Some("/ping"));
    }

    #[test]
    fn path_needs_one_value_for_each_part() {
        assert_eq!(LIDS.path(&["default"]), None);
        assert_eq!(LIDS.path(&["default", "1@lid", "extra"]), None);
    }

    /// Nothing listens there, so a request that went out would be `Network`.
    fn client() -> WahaClient {
        let base = reqwest::Url::parse("http://127.0.0.1:1").expect("a URL");
        WahaClient::new(crate::ClientConfig::new(base)).expect("client builds")
    }

    /// An entry of [`ENDPOINTS`].
    fn listed(method: Method, path: &str) -> &'static EndpointSpec {
        let mut endpoints = ENDPOINTS.iter();
        endpoints
            .find(|spec| spec.method == method && spec.path_template == path)
            .expect("an endpoint")
    }

    /// The contract test doesn't see an endpoint that isn't in the list.
    #[tokio::test]
    async fn an_endpoint_that_is_not_in_the_list_is_not_sent() {
        static STRAY: EndpointSpec = EndpointSpec::new(Method::GET, "/api/stray");
        // The same request as a listed one, but nothing checks this copy.
        static COPY: EndpointSpec = EndpointSpec::new(Method::GET, "/api/sessions");
        let client = client();
        for endpoint in [&STRAY, &COPY] {
            let call = client.call(endpoint, Scope::Server, &[]);
            let result: Result<serde_json::Value, ApiError> = call.send().await;
            assert!(
                matches!(result, Err(ApiError::InvalidRequest { .. })),
                "{}: {result:?}",
                endpoint.path_template
            );
        }
    }

    /// The contract test checks the listed model, so it must be the one that
    /// is decoded.
    #[cfg(debug_assertions)]
    #[tokio::test]
    #[should_panic(expected = "GET /api/server/version: decoded as another model than it lists")]
    async fn decoding_another_model_than_the_listed_one_panics() {
        let version = listed(Method::GET, "/api/server/version");
        let client = client();
        let call = client.call(version, Scope::Server, &[]);
        let _ = call.send::<serde_json::Value>().await;
    }

    #[cfg(debug_assertions)]
    #[tokio::test]
    #[should_panic(expected = "GET /api/{session}/groups: decoded as another model than it lists")]
    async fn decoding_a_model_that_is_not_listed_panics() {
        let groups = listed(Method::GET, "/api/{session}/groups");
        let client = client();
        let call = client.call(groups, Scope::Server, &["default"]);
        let _ = call.send::<crate::Picture>().await;
    }

    /// What the contract test checks is what can be sent.
    #[tokio::test]
    async fn a_call_that_does_not_fit_its_endpoint_is_not_sent() {
        let client = client();
        let lids = listed(Method::GET, "/api/{session}/lids");
        let call = |values| client.call(lids, Scope::Server, values);
        let unlisted = [("limit", "1".to_owned()), ("page", "0".to_owned())];
        // JSON map keys must be strings.
        let not_json = BTreeMap::from([(vec![1], 1)]);
        for call in [
            call(&[]),
            call(&["default"]).query(unlisted),
            call(&["default"]).body(&not_json),
        ] {
            let result: Result<Vec<crate::LidPair>, ApiError> = call.send().await;
            assert!(
                matches!(result, Err(ApiError::InvalidRequest { .. })),
                "{result:?}"
            );
        }
    }
}
