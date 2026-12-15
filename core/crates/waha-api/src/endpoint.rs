//! The WAHA endpoints this crate calls, as data (spec M1-07, R2).

use std::sync::LazyLock;

use reqwest::Method;
use waha_types::Shape;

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

/// Every endpoint this crate calls, each one once.
pub static ENDPOINTS: LazyLock<Vec<&'static EndpointSpec>> = LazyLock::new(Vec::new);
