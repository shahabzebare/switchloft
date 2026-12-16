//! Compares the endpoints and events with an OpenAPI document (R3, R4).

use std::fmt;

use serde::Deserialize;
use serde_json::Value;
use waha_api::EndpointSpec;
use waha_types::{Model, Shape};
use waha_ws::EventModel;

use crate::document::{Document, Object};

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
    /// The list names a model for an answer whose fields the document gives.
    Response,
    /// The response schema has the field that isn't an `Option`.
    ResponseField,
    /// The document describes the event.
    Webhook,
    /// The payload schema has the field that isn't an `Option`.
    PayloadField,
    /// The envelope schema has the field that isn't an `Option`.
    EnvelopeField,
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Check::Path => "path",
            Check::Method => "method",
            Check::Query => "query",
            Check::RequestField => "request-field",
            Check::RequestRequired => "request-required",
            Check::Response => "response",
            Check::ResponseField => "response-field",
            Check::Webhook => "webhook",
            Check::PayloadField => "payload-field",
            Check::EnvelopeField => "envelope-field",
        })
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Subject::Endpoint(subject) | Subject::Event(subject)) = &self.subject;
        write!(f, "{subject}: {} {}", self.check, self.field)
    }
}

/// Every disagreement about one endpoint.
pub fn check_endpoint(document: &Document, spec: &EndpointSpec) -> Vec<Finding> {
    let subject = Subject::Endpoint(format!("{} {}", spec.method, spec.path_template));
    let finding = |check, field: &str| Finding {
        subject: subject.clone(),
        check,
        field: field.to_owned(),
    };
    let Some(path) = document.path(spec.path_template) else {
        return vec![finding(Check::Path, "")];
    };
    let Some(operation) = path.get(spec.method.as_str().to_ascii_lowercase()) else {
        return vec![finding(Check::Method, "")];
    };

    let declared = document.query_params(path, operation);
    let mut findings: Vec<Finding> = spec
        .query
        .iter()
        .filter(|name| !declared.contains(*name))
        .map(|name| finding(Check::Query, name))
        .collect();

    let compare = Comparison { document };
    let no_fields = Shape::Object(Model {
        name: "no body",
        fields: Vec::new(),
        decoded: None,
    });
    let sent = spec.request.map_or(no_fields, |shape| shape());
    let gaps = compare.request(&sent, document.request(operation), "");
    findings.extend(gaps.iter().map(|gap| match gap {
        Gap::NotInSchema(field) => finding(Check::RequestField, field),
        Gap::NotSent(field) => finding(Check::RequestRequired, field),
    }));
    let read = spec.response.map_or(Shape::Leaf, |shape| shape());
    let answer = document.response(operation);
    if is_untyped(&read) && answer.is_some_and(|schema| document.has_fields(schema)) {
        findings.push(finding(Check::Response, ""));
    }
    let missing = compare.response(&read, answer, "").into_iter();
    findings.extend(missing.map(|field| finding(Check::ResponseField, &field)));
    findings
}

/// Whether there is no field to compare.
fn is_untyped(shape: &Shape) -> bool {
    match shape {
        Shape::Leaf => true,
        Shape::List(item) => is_untyped(item),
        Shape::Object(_) | Shape::OneOf(_) => false,
    }
}

/// Every disagreement about one event. `envelope` is compared only when the
/// webhook's body is the envelope, with the payload inside.
pub fn check_event(document: &Document, model: &EventModel, envelope: &Shape) -> Vec<Finding> {
    let finding = |check, field: String| Finding {
        subject: Subject::Event(model.event.to_owned()),
        check,
        field,
    };
    let Some(body) = document.webhook_body(model.event) else {
        return vec![finding(Check::Webhook, String::new())];
    };
    let compare = Comparison { document };
    let in_envelope = document
        .objects(body)
        .iter()
        .find_map(|object| object.properties.get("payload").copied());
    let mut findings = Vec::new();
    if in_envelope.is_some() {
        let missing = compare.response(envelope, Some(body), "").into_iter();
        findings.extend(missing.map(|field| finding(Check::EnvelopeField, field)));
    }
    let payload = in_envelope.unwrap_or(body);
    let missing = compare.response(&(model.payload)(), Some(payload), "");
    let missing = missing.into_iter();
    findings.extend(missing.map(|field| finding(Check::PayloadField, field)));
    findings
}

/// One way in which a request doesn't fit its schema.
enum Gap {
    /// A request can send the field, but the schema lacks it.
    NotInSchema(String),
    /// The schema requires the field, but not every request has it.
    NotSent(String),
}

/// Compares shapes with the schemas of one document. Each function takes the
/// name of the field that the shape is in, such as `file.`, as `at`.
struct Comparison<'a> {
    document: &'a Document,
}

impl Comparison<'_> {
    /// The fields that aren't an `Option` and that `schema` lacks. An optional
    /// field counts as far as the schema has it: then what is inside it must
    /// fit too.
    fn response(&self, shape: &Shape, schema: Option<&Value>, at: &str) -> Vec<String> {
        match shape {
            Shape::Leaf => Vec::new(),
            Shape::List(item) => {
                let items = schema.and_then(|schema| self.document.items(schema));
                self.response(item, items, at)
            }
            Shape::OneOf(models) => {
                let models = models.iter();
                fewest(models.map(|model| self.response_object(model, schema, at)))
            }
            Shape::Object(model) => self.response_object(model, schema, at),
        }
    }

    fn response_object(&self, model: &Model, schema: Option<&Value>, at: &str) -> Vec<String> {
        let missing = |object: &Object<'_>| -> Vec<String> {
            let fields = model.fields.iter();
            fields
                .flat_map(|field| {
                    let path = format!("{at}{}", field.name);
                    match object.properties.get(field.name.as_str()) {
                        Some(schema) => {
                            self.response(&field.shape, Some(schema), &format!("{path}."))
                        }
                        None if field.required => vec![path],
                        None => Vec::new(),
                    }
                })
                .collect()
        };
        fewest(self.objects(schema).iter().map(missing))
    }

    /// How requests with this shape don't fit `schema`.
    fn request(&self, shape: &Shape, schema: Option<&Value>, at: &str) -> Vec<Gap> {
        match shape {
            // The model doesn't say what it sends, so a field that the schema
            // requires might be missing.
            Shape::Leaf => {
                let objects = self.objects(schema);
                let required = objects.iter().map(|object| object.required.iter());
                fewest(required.map(|names| {
                    names
                        .map(|name| Gap::NotSent(format!("{at}{name}")))
                        .collect()
                }))
            }
            Shape::List(item) => {
                let items = schema.and_then(|schema| self.document.items(schema));
                self.request(item, items, at)
            }
            // The app can send each of them, so each must fit.
            Shape::OneOf(models) => {
                let models = models.iter();
                models
                    .flat_map(|model| self.request_object(model, schema, at))
                    .collect()
            }
            Shape::Object(model) => self.request_object(model, schema, at),
        }
    }

    fn request_object(&self, model: &Model, schema: Option<&Value>, at: &str) -> Vec<Gap> {
        let gaps = |object: &Object<'_>| -> Vec<Gap> {
            let not_sent = object
                .required
                .iter()
                .filter(|name| {
                    let mut fields = model.fields.iter();
                    !fields.any(|field| field.required && field.name == **name)
                })
                .map(|name| Gap::NotSent(format!("{at}{name}")));
            let sent = model.fields.iter().flat_map(|field| {
                let path = format!("{at}{}", field.name);
                match object.properties.get(field.name.as_str()) {
                    Some(schema) => self.request(&field.shape, Some(schema), &format!("{path}.")),
                    None => vec![Gap::NotInSchema(path)],
                }
            });
            sent.chain(not_sent).collect()
        };
        fewest(self.objects(schema).iter().map(gaps))
    }

    /// What `schema` accepts. No schema accepts an object without fields.
    fn objects<'a>(&'a self, schema: Option<&'a Value>) -> Vec<Object<'a>> {
        schema.map_or_else(
            || vec![Object::default()],
            |schema| self.document.objects(schema),
        )
    }
}

/// The shortest list: how the closest choice of a `oneOf` doesn't fit.
fn fewest<T>(lists: impl Iterator<Item = Vec<T>>) -> Vec<T> {
    lists.min_by_key(Vec::len).unwrap_or_default()
}
