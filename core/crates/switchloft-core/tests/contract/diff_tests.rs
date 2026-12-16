//! Tests of the diff tool (R7, R8).

use serde_json::{Value, json};
use waha_api::ENDPOINTS;
use waha_ws::EVENT_MODELS;

use crate::diff::{Report, Used, used_by_the_app};
use crate::pinned_json;

/// `POST /send` takes a `Message` with a `File` in it, `GET /ping` answers
/// with a `Pong`, and the event `sent` posts a `Message`.
fn document() -> Value {
    let reference = |name: &str| json!({ "$ref": format!("#/components/schemas/{name}") });
    let body =
        |name: &str| json!({ "content": { "application/json": { "schema": reference(name) } } });
    json!({
        "openapi": "3.1.0",
        "info": { "version": "1" },
        "paths": {
            "/send": { "post": { "summary": "Send", "requestBody": body("Message"), "responses": {} } },
            "/ping": { "get": { "responses": { "200": body("Pong") } } }
        },
        "webhooks": { "sent": { "post": { "requestBody": body("Message") } } },
        "components": { "schemas": {
            "Message": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "example": "Hi" },
                    "description": { "type": "string" },
                    "file": { "allOf": [reference("File")] }
                },
                "required": ["text", "file"]
            },
            "File": { "type": "object", "properties": { "url": { "type": "string" } } },
            "Pong": { "type": "object", "properties": { "message": { "type": "string" } } }
        } }
    })
}

fn used() -> [Used; 3] {
    [
        Used::endpoint("POST", "/send"),
        Used::endpoint("GET", "/ping"),
        Used::event("sent"),
    ]
}

/// [`document`] with one change, compared with the original.
fn after(change: impl FnOnce(&mut Value)) -> Report {
    let mut new = document();
    new["info"]["version"] = json!("2");
    change(&mut new);
    Report::new(&document(), &new, &used())
}

#[test]
fn a_changed_schema_changes_everything_that_reaches_it() {
    let report = after(|new| {
        new["components"]["schemas"]["File"]["properties"]["size"] = json!({ "type": "number" });
    });
    assert_eq!(report.changed(), ["POST /send", "sent"]);
    let summary = report.summary();
    for text in ["`1` → `2`", "`POST /send`", "`sent`", "File", "size"] {
        assert!(summary.contains(text), "{text} isn't in {summary}");
    }
    assert!(!summary.contains("/ping"), "{summary}");
    let line = "+ components > schemas > File > properties > size: {\"type\":\"number\"}";
    assert!(
        report.full().lines().any(|full| full == line),
        "{}",
        report.full()
    );
}

#[test]
fn a_removed_endpoint_or_event_is_a_change() {
    let report = after(|new| {
        new["paths"]
            .as_object_mut()
            .expect("an object")
            .remove("/ping");
        new["webhooks"]
            .as_object_mut()
            .expect("an object")
            .remove("sent");
    });
    assert_eq!(report.changed(), ["GET /ping", "sent"]);
}

/// The new param, the new value and the old one.
#[test]
fn a_change_in_the_operation_itself_is_a_change() {
    let report = after(|new| {
        new["paths"]["/send"]["post"]["deprecated"] = json!(true);
        new["openapi"] = json!("3.2.0");
    });
    assert_eq!(report.changed(), ["POST /send"]);
    let full = report.full();
    for line in [
        "+ paths > /send > post > deprecated: true",
        "~ openapi: \"3.1.0\" => \"3.2.0\"",
        "~ info > version: \"1\" => \"2\"",
    ] {
        assert!(full.lines().any(|full| full == line), "{line} in {full}");
    }
}

#[test]
fn an_endpoint_the_app_does_not_use_is_only_in_the_full_diff() {
    let report = after(|new| {
        new["paths"]["/other"] = json!({ "get": {} });
        new["components"]["schemas"]["Other"] = json!({ "type": "object" });
    });
    assert!(report.changed().is_empty());
    assert!(!report.summary().contains("/other"), "{}", report.summary());
    assert!(report.full().contains("/other"), "{}", report.full());
}

/// WAHA 2026.11.1 changed the example ids of almost every endpoint. A
/// nightly failure for that would say nothing about the contract, so texts
/// and examples are only counted.
#[test]
fn texts_and_examples_are_counted_but_are_not_a_change() {
    let report = after(|new| {
        new["paths"]["/send"]["post"]["summary"] = json!("Send it");
        new["components"]["schemas"]["Message"]["properties"]["text"]["example"] = json!("Hello");
        new["components"]["schemas"]["Pong"]["description"] = json!("new");
    });
    assert!(report.changed().is_empty(), "{:?}", report.changed());
    let summary = report.summary();
    assert!(summary.contains("3 differ only"), "{summary}");
    assert!(report.full().contains("Send it"), "{}", report.full());
}

/// A property can be called `description`, as a group's is.
#[test]
fn a_property_named_like_a_text_is_a_change() {
    let report = after(|new| {
        let message = &mut new["components"]["schemas"]["Message"];
        message["properties"]["description"]["type"] = json!("number");
    });
    assert_eq!(report.changed(), ["POST /send", "sent"]);
}

/// The order of keys, of `required` and of `parameters` means nothing.
#[test]
fn a_new_order_is_not_a_change() {
    let mut old = document();
    let parameter = |name: &str| json!({ "name": name, "in": "query" });
    old["paths"]["/ping"]["get"]["parameters"] = json!([parameter("a"), parameter("b")]);
    let mut new = old.clone();
    new["components"]["schemas"]["Message"]["required"] = json!(["file", "text"]);
    new["paths"]["/ping"]["get"]["parameters"] = json!([parameter("b"), parameter("a")]);
    let report = Report::new(&old, &new, &used());
    assert_eq!(report.full(), "");

    new["paths"]["/ping"]["get"]["parameters"] = json!([parameter("b")]);
    let report = Report::new(&old, &new, &used());
    assert_eq!(report.changed(), ["GET /ping"]);
}

/// The document comes from the network, and the summary is Markdown.
#[test]
fn text_from_the_document_cannot_break_out_of_the_summary() {
    let report = after(|new| {
        new["components"]["schemas"]["File"]["properties"]["a`b\n# c"] =
            json!({ "enum": ["<img src=x>` [x](https://evil.example)"] });
    });
    let summary = report.summary();
    let line = summary
        .lines()
        .find(|line| line.contains("<img"))
        .unwrap_or_else(|| panic!("no line for the property in {summary}"));
    assert_eq!(line.matches('`').count() % 2, 0, "{line}");
    let outside: String = line.split('`').step_by(2).collect();
    assert!(!outside.contains(['<', '[', '#']), "{outside}");
    assert!(
        !summary.lines().any(|line| line.starts_with("# c")),
        "{summary}"
    );
}

#[test]
fn the_app_uses_every_endpoint_and_event_once() {
    let used = used_by_the_app();
    assert_eq!(used.len(), ENDPOINTS.len() + EVENT_MODELS.len());
    let labels: Vec<&str> = used.iter().map(|one| one.label.as_str()).collect();
    assert!(labels.contains(&"POST /api/sendText"), "{labels:?}");
    assert!(labels.contains(&"message.any"), "{labels:?}");
}

/// Each place must exist in the pinned document, or a change there would go
/// unseen.
#[test]
fn every_endpoint_and_event_is_found_in_the_pinned_document() {
    let pinned = pinned_json();
    let mut without_paths = pinned.clone();
    without_paths["paths"] = json!({});
    without_paths["webhooks"] = json!({});
    let used = used_by_the_app();
    let report = Report::new(&pinned, &without_paths, &used);
    let labels: Vec<&str> = used.iter().map(|one| one.label.as_str()).collect();
    assert_eq!(report.changed(), labels);
    assert!(!labels.is_empty());

    let same = Report::new(&pinned, &pinned, &used);
    assert!(same.changed().is_empty());
    assert_eq!(same.full(), "");
    assert!(same.summary().contains("No endpoint or event"));
}
