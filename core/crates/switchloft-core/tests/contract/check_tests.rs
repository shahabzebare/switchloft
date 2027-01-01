//! Self-tests of the checker on small hand-written documents (AC2, AC3).

use serde_json::{Value, json};
use waha_api::{EndpointSpec, Method, ReachesWhatsApp};
use waha_types::{Field, Model, Shape, WireType};
use waha_ws::EventModel;

use crate::check::{Check, Finding, Subject, check_endpoint, check_event};
use crate::document::Document;

/// How an endpoint names its request or response model.
type ShapeOf = fn() -> Shape;

/// An object with these fields. A name that ends in `?` isn't required.
fn object(fields: &[&str]) -> Shape {
    fields_of(fields.iter().map(|&name| (name, Shape::Leaf)).collect())
}

fn fields_of(fields: Vec<(&str, Shape)>) -> Shape {
    Shape::Object(model(fields))
}

fn model(fields: Vec<(&str, Shape)>) -> Model {
    let fields = fields.into_iter();
    Model {
        name: "Test",
        fields: fields
            .map(|(name, shape)| Field {
                name: name.trim_end_matches('?').to_owned(),
                required: !name.ends_with('?'),
                shape,
            })
            .collect(),
        decoded: None,
    }
}

/// `PUT /api/things/{id}` takes a `NewThing` and answers with a list of
/// `Thing`s. Both use every way to compose a schema.
fn things() -> Document {
    let json_body =
        |schema: Value| json!({ "content": { "application/json": { "schema": schema } } });
    Document::new(json!({
        "paths": { "/api/things/{id}": { "put": {
            "parameters": [
                { "name": "id", "in": "path", "required": true },
                { "$ref": "#/components/parameters/Force" }
            ],
            "requestBody": json_body(json!({ "$ref": "#/components/schemas/NewThing" })),
            "responses": {
                "201": json_body(json!({ "type": "array", "items": { "$ref": "#/components/schemas/Thing" } })),
                "default": json_body(json!({ "type": "object", "properties": { "error": {} } }))
            }
        } } },
        "components": {
            "parameters": { "Force": { "name": "force", "in": "query" } },
            "schemas": {
                "Named": { "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] },
                "NewThing": {
                    "allOf": [{ "$ref": "#/components/schemas/Named" }],
                    "properties": {
                        "note": { "type": "string" },
                        "file": { "oneOf": [{ "$ref": "#/components/schemas/Link" }, { "$ref": "#/components/schemas/Bytes" }] }
                    }
                },
                "Link": { "type": "object", "properties": { "url": {} }, "required": ["url"] },
                "Bytes": { "type": "object", "properties": { "data": {}, "name": {} }, "required": ["data", "name"] },
                "Thing": {
                    "allOf": [{ "$ref": "#/components/schemas/Named" }],
                    "properties": { "owner": { "type": ["object", "null"], "properties": { "id": {} } } }
                }
            }
        }
    }))
}

/// An endpoint that matches [`things`].
fn put_thing() -> EndpointSpec {
    EndpointSpec {
        method: Method::PUT,
        path_template: "/api/things/{id}",
        query: &["force"],
        request: Some(|| {
            let link = model(vec![("url", Shape::Leaf)]);
            let bytes = model(vec![("data", Shape::Leaf), ("name", Shape::Leaf)]);
            let file = Shape::OneOf(vec![link, bytes]);
            fields_of(vec![
                ("name", Shape::Leaf),
                ("note?", Shape::Leaf),
                ("file?", file),
            ])
        }),
        response: Some(|| {
            let thing = fields_of(vec![("name", Shape::Leaf), ("owner?", object(&["id"]))]);
            Shape::List(Box::new(thing))
        }),
        reaches_whatsapp: ReachesWhatsApp::Never,
    }
}

/// The checks and fields that `spec` fails against [`things`].
fn failures(spec: &EndpointSpec) -> Vec<(Check, String)> {
    let findings = check_endpoint(&things(), spec).into_iter();
    findings
        .map(|finding| {
            let name = format!("{} {}", spec.method, spec.path_template);
            assert_eq!(finding.subject, Subject::Endpoint(name));
            (finding.check, finding.field)
        })
        .collect()
}

fn failure(check: Check, field: &str) -> Vec<(Check, String)> {
    vec![(check, field.to_owned())]
}

#[test]
fn an_endpoint_that_matches_the_document_passes() {
    assert_eq!(failures(&put_thing()), []);
}

#[test]
fn a_fake_path_fails() {
    let spec = EndpointSpec {
        path_template: "/api/thing/{id}",
        ..put_thing()
    };
    assert_eq!(failures(&spec), failure(Check::Path, ""));
}

#[test]
fn a_fake_method_fails() {
    let spec = EndpointSpec {
        method: Method::POST,
        ..put_thing()
    };
    assert_eq!(failures(&spec), failure(Check::Method, ""));
}

/// `id` is a param too, but in the path.
#[test]
fn a_fake_query_param_fails() {
    for fake in ["froce", "id"] {
        let query: &'static [&'static str] = if fake == "id" {
            &["force", "id"]
        } else {
            &["force", "froce"]
        };
        let spec = EndpointSpec {
            query,
            ..put_thing()
        };
        assert_eq!(failures(&spec), failure(Check::Query, fake));
    }
}

/// Also when the field is sent only sometimes, and inside another field.
#[test]
fn an_extra_request_field_fails() {
    let cases: [(ShapeOf, &str); 3] = [
        (|| object(&["name", "colour"]), "colour"),
        (|| object(&["name", "colour?"]), "colour"),
        (
            || {
                let file = object(&["url", "size?"]);
                fields_of(vec![("name", Shape::Leaf), ("file", file)])
            },
            "file.size",
        ),
    ];
    for (request, field) in cases {
        let spec = EndpointSpec {
            request: Some(request),
            ..put_thing()
        };
        assert_eq!(failures(&spec), failure(Check::RequestField, field));
    }
}

/// Also when the field is sent only sometimes, inside another field, and
/// when the request's JSON is untyped or there is no body at all.
#[test]
fn a_missing_required_request_field_fails() {
    let cases: [(Option<ShapeOf>, &str); 5] = [
        (Some(|| object(&["note"])), "name"),
        (Some(|| object(&["name?"])), "name"),
        (
            Some(|| {
                let file = object(&["data", "name?"]);
                fields_of(vec![("name", Shape::Leaf), ("file", file)])
            }),
            "file.name",
        ),
        (Some(|| Shape::Leaf), "name"),
        (None, "name"),
    ];
    for (request, field) in cases {
        let spec = EndpointSpec {
            request,
            ..put_thing()
        };
        assert_eq!(failures(&spec), failure(Check::RequestRequired, field));
    }
}

/// Only for fields that aren't an `Option`, and inside an optional field only
/// when the document has that field.
#[test]
fn a_response_field_that_the_schema_lacks_fails() {
    let cases: [(ShapeOf, &[&str]); 4] = [
        (|| object(&["name", "colour"]), &["colour"]),
        (|| object(&["name", "colour?"]), &[]),
        (
            || fields_of(vec![("owner?", object(&["id", "age"]))]),
            &["owner.age"],
        ),
        (|| fields_of(vec![("maker?", object(&["id"]))]), &[]),
    ];
    for (thing, missing) in cases {
        // A response that is one object where the document has a list fails
        // too, so compare with the list's items.
        let items = check_items(thing());
        assert_eq!(items, missing, "{:?}", thing());
    }
    let one = EndpointSpec {
        response: Some(|| object(&["name"])),
        ..put_thing()
    };
    assert_eq!(failures(&one), failure(Check::ResponseField, "name"));
}

/// The fields of `item` that a `Thing` in the answer's list lacks.
fn check_items(item: Shape) -> Vec<String> {
    use std::sync::Mutex;
    // `response` is a plain `fn`, so the shape goes through a static.
    static ITEM: Mutex<Shape> = Mutex::new(Shape::Leaf);
    *ITEM.lock().expect("not poisoned") = item;
    let spec = EndpointSpec {
        response: Some(|| Shape::List(Box::new(ITEM.lock().expect("not poisoned").clone()))),
        ..put_thing()
    };
    let failures = failures(&spec).into_iter();
    failures
        .map(|(check, field)| {
            assert_eq!(check, Check::ResponseField);
            field
        })
        .collect()
}

/// A field that isn't an `Option` can't be checked against a document without
/// a schema, so it needs an exception.
#[test]
fn a_response_without_a_schema_fails_a_typed_model() {
    let document = Document::new(json!({ "paths": { "/ping": { "get": {
        "responses": { "200": { "description": "" } }
    } } } }));
    let spec = |response| EndpointSpec {
        method: Method::GET,
        path_template: "/ping",
        query: &[],
        request: None,
        response,
        reaches_whatsapp: ReachesWhatsApp::Never,
    };
    assert_eq!(check_endpoint(&document, &spec(None)), []);
    let finding = Finding {
        subject: Subject::Endpoint("GET /ping".to_owned()),
        check: Check::ResponseField,
        field: "message".to_owned(),
    };
    let typed = spec(Some(|| object(&["message", "note?"])));
    assert_eq!(check_endpoint(&document, &typed), [finding]);
}

/// Without a model, nothing compares the answer with the document. So an
/// endpoint may lack one only while the document names no field.
#[test]
fn an_answer_with_fields_in_the_document_needs_a_model() {
    let thing = json!({ "type": "object", "properties": { "id": {} } });
    let schemas = [
        (json!({}), false),
        (json!({ "type": "object" }), false),
        (
            json!({ "type": "array", "items": { "type": "object" } }),
            false,
        ),
        (thing.clone(), true),
        (json!({ "type": "array", "items": thing }), true),
        (json!({ "oneOf": [{ "type": "string" }, thing] }), true),
    ];
    let untyped: [Option<ShapeOf>; 3] = [
        None,
        Some(|| Shape::Leaf),
        Some(|| Shape::List(Box::new(Shape::Leaf))),
    ];
    for (schema, has_fields) in schemas {
        let document = Document::new(json!({ "paths": { "/thing": { "get": {
            "responses": { "200": { "content": { "application/json": { "schema": schema } } } }
        } } } }));
        for response in untyped {
            let spec = EndpointSpec {
                method: Method::GET,
                path_template: "/thing",
                query: &[],
                request: None,
                response,
                reaches_whatsapp: ReachesWhatsApp::Never,
            };
            let finding = Finding {
                subject: Subject::Endpoint("GET /thing".to_owned()),
                check: Check::Response,
                field: String::new(),
            };
            let expected: Vec<Finding> = has_fields.then_some(finding).into_iter().collect();
            assert_eq!(check_endpoint(&document, &spec), expected, "{schema}");
        }
    }
}

// ---- events -------------------------------------------------------------------

/// `in.envelope` posts an envelope with the payload in it, `alone` only the
/// payload.
fn webhooks() -> Document {
    let hook = |schema: Value| json!({ "post": { "requestBody": { "content": { "application/json": { "schema": schema } } } } });
    Document::new(json!({
        "webhooks": {
            "in.envelope": hook(json!({ "$ref": "#/components/schemas/Hook" })),
            "alone": hook(json!({ "$ref": "#/components/schemas/Payload" }))
        },
        "components": { "schemas": {
            "Hook": { "type": "object", "properties": {
                "id": {}, "event": {}, "payload": { "$ref": "#/components/schemas/Payload" },
                "me": { "allOf": [{ "type": "object", "properties": { "id": {} } }] }
            } },
            "Payload": { "type": "object", "properties": { "id": {}, "group": { "type": "object" } } }
        } }
    }))
}

fn envelope(fields: Vec<(&str, Shape)>) -> Shape {
    let mut all = vec![("id", Shape::Leaf), ("event", Shape::Leaf)];
    all.extend(fields);
    fields_of(all)
}

fn event_failures(event: &'static str, payload: fn() -> Shape, envelope: &Shape) -> Vec<Finding> {
    check_event(&webhooks(), &EventModel { event, payload }, envelope)
}

fn event_finding(event: &str, check: Check, field: &str) -> Finding {
    Finding {
        subject: Subject::Event(event.to_owned()),
        check,
        field: field.to_owned(),
    }
}

#[test]
fn an_event_that_matches_the_document_passes() {
    let envelope = envelope(vec![
        ("payload", Shape::Leaf),
        ("me?", object(&["id"])),
        ("region?", Shape::Leaf),
    ]);
    for event in ["in.envelope", "alone"] {
        let payload = || object(&["id", "tag?"]);
        assert_eq!(event_failures(event, payload, &envelope), [], "{event}");
    }
}

/// AC3.
#[test]
fn a_required_payload_field_that_the_webhook_lacks_fails() {
    for event in ["in.envelope", "alone"] {
        assert_eq!(
            event_failures(event, || object(&["id", "tag"]), &envelope(vec![])),
            [event_finding(event, Check::PayloadField, "tag")]
        );
        // `group` is in the schema, but the document says nothing about what
        // is in it.
        let untyped = || fields_of(vec![("group", object(&["id"]))]);
        assert_eq!(
            event_failures(event, untyped, &envelope(vec![])),
            [event_finding(event, Check::PayloadField, "group.id")]
        );
    }
}

/// Only where the document describes the envelope.
#[test]
fn a_required_envelope_field_that_the_webhook_lacks_fails() {
    let envelope = envelope(vec![
        ("region", Shape::Leaf),
        ("me?", object(&["id", "name"])),
    ]);
    let payload = || object(&["id"]);
    assert_eq!(
        event_failures("in.envelope", payload, &envelope),
        ["region", "me.name"].map(|field| event_finding(
            "in.envelope",
            Check::EnvelopeField,
            field
        ))
    );
    assert_eq!(event_failures("alone", payload, &envelope), []);
}

#[test]
fn an_event_without_a_webhook_fails() {
    assert_eq!(
        event_failures("gone", || object(&["id"]), &envelope(vec![])),
        [event_finding("gone", Check::Webhook, "")]
    );
}

/// The whole way from a Rust type: `thumbnail` isn't an `Option`.
#[test]
fn a_rust_model_with_a_field_that_the_webhook_lacks_fails() {
    #[derive(serde::Deserialize)]
    #[allow(dead_code, reason = "only its field list is used")]
    struct Picture {
        id: String,
        caption: Option<String>,
        thumbnail: String,
    }
    waha_types::wire_model!(response Picture { id, caption, thumbnail });
    assert_eq!(
        event_failures("alone", Picture::shape, &envelope(vec![])),
        [event_finding("alone", Check::PayloadField, "thumbnail")]
    );
}
