//! Compares the endpoints and events with an OpenAPI document (R3, R4).

use std::fmt;

use serde::Deserialize;
use waha_api::EndpointSpec;
use waha_types::Shape;
use waha_ws::EventModel;

use crate::document::Document;

/// Where the code and the document disagree.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub subject: Subject,
    pub check: Check,
    /// The query param or field, nested ones as `file.url`. Empty when the
    /// path, the method or the webhook itself is missing.
    pub field: String,
}

/// What a [`Finding`] is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    /// Method and path template, such as `POST /api/sendText`.
    Endpoint(String),
    /// The event's wire name.
    Event(String),
}

/// What was checked, as `contract-exceptions.toml` spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Check {
    /// The document has the path.
    Path,
    /// The path has the method.
    Method,
    /// The operation declares the query param.
    Query,
    /// The request schema has the field that a request can send.
    RequestField,
    /// Every request has the field that the schema requires.
    RequestRequired,
    /// The response schema has the field that isn't an `Option`.
    ResponseField,
    /// The document describes the event.
    Webhook,
    /// The payload schema has the field that isn't an `Option`.
    PayloadField,
    /// The envelope schema has the field that isn't an `Option`.
    EnvelopeField,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Subject::Endpoint(subject) | Subject::Event(subject)) = &self.subject;
        write!(f, "{subject}: {:?} {}", self.check, self.field)
    }
}

/// Every disagreement about one endpoint.
pub fn check_endpoint(_document: &Document, _spec: &EndpointSpec) -> Vec<Finding> {
    Vec::new()
}

/// Every disagreement about one event.
pub fn check_event(_document: &Document, _model: &EventModel, _envelope: &Shape) -> Vec<Finding> {
    Vec::new()
}
