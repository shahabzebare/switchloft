//! The WAHA endpoints this crate calls, as data, and the requests built from
//! them (spec M1-07, R2).
//!
//! Each endpoint module declares its endpoints with [`endpoints!`] and sends
//! every request with [`WahaClient::call`], so no request can have a method,
//! path or query name that [`ENDPOINTS`] doesn't list.

use std::sync::LazyLock;

use reqwest::Method;
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use waha_types::{Shape, WireType};

use crate::client::ResponseRule;
use crate::path::segment;
use crate::{ApiError, Scope, WahaClient};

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
    /// The model of a successful answer. `None` when WAHA's document gives no
    /// schema for it, or this crate doesn't read it.
    pub response: Option<fn() -> Shape>,
}

impl EndpointSpec {
    /// An endpoint without query params, request body or response model.
    pub(crate) const fn new(method: Method, path_template: &'static str) -> Self {
        Self {
            method,
            path_template,
            query: &[],
            request: None,
            response: None,
        }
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
    method: Method,
    path: String,
    /// The query names that the endpoint lists.
    listed: &'static [&'static str],
    query: Vec<Param>,
    body: Option<Vec<u8>>,
    rule: ResponseRule,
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
        Call {
            client: self,
            scope,
            method: endpoint.method.clone(),
            problem: path
                .is_none()
                .then_some("the endpoint's path takes another number of values"),
            path: path.unwrap_or_default(),
            listed: endpoint.query,
            query: Vec::new(),
            body: None,
            rule: ResponseRule::Usual,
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
            .any(|(name, _)| !self.listed.contains(name))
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

    /// Sends the request and decodes the answer. Only a `GET` is ever
    /// retried.
    pub(crate) async fn send<T: DeserializeOwned>(self) -> Result<T, ApiError> {
        if let Some(reason) = self.problem {
            return Err(ApiError::InvalidRequest { reason });
        }
        self.client
            .execute(
                self.scope,
                self.method,
                &self.path,
                &self.query,
                self.body,
                self.rule,
            )
            .await
    }

    /// [`Self::send`] for an endpoint whose 2xx means that it worked,
    /// whatever the body: WAHA documents none.
    pub(crate) async fn send_ignoring_body(self) -> Result<(), ApiError> {
        match self.send().await {
            // `Decode` only comes from a 2xx, here one that isn't JSON.
            Ok(IgnoredAny) | Err(ApiError::Decode { .. }) => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// Requests by path, for the client's own tests. The endpoint functions can't
/// use them: all of theirs come from an [`EndpointSpec`].
#[cfg(test)]
impl WahaClient {
    fn raw(&self, scope: Scope, method: Method, path: &str) -> Call<'_> {
        Call {
            client: self,
            scope,
            method,
            path: path.to_owned(),
            listed: &[],
            query: Vec::new(),
            body: None,
            rule: ResponseRule::Usual,
            problem: None,
        }
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        scope: Scope,
        path: &str,
        query: &[Param],
    ) -> Result<T, ApiError> {
        self.send_query(scope, Method::GET, path, query).await
    }

    pub(crate) async fn send_query<T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        query: &[Param],
    ) -> Result<T, ApiError> {
        let mut call = self.raw(scope, method, path);
        call.query = query.to_vec();
        call.send().await
    }

    pub(crate) async fn send<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ApiError> {
        let call = self.raw(scope, method, path);
        let call = match body {
            Some(body) => call.body(body),
            None => call,
        };
        call.send().await
    }
}

#[cfg(test)]
mod tests {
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

    /// What the contract test checks is what can be sent.
    #[tokio::test]
    async fn a_call_that_does_not_fit_its_endpoint_is_not_sent() {
        let client = client();
        let lids = listed(Method::GET, "/api/{session}/lids");
        let call = |values| client.call(lids, Scope::Server, values);
        let unlisted = [("limit", "1".to_owned()), ("page", "0".to_owned())];
        for call in [call(&[]), call(&["default"]).query(unlisted)] {
            let result: Result<serde_json::Value, ApiError> = call.send().await;
            assert!(
                matches!(result, Err(ApiError::InvalidRequest { .. })),
                "{result:?}"
            );
        }
    }
}
