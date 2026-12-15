//! The contract test (spec M1-07): `waha-api` and `waha-ws` against the
//! pinned WAHA OpenAPI document in `tools/openapi/`. It reads only local
//! files, so it needs no network and no Docker (R6).

#[path = "contract/check.rs"]
mod check;
#[path = "contract/check_tests.rs"]
mod check_tests;
#[path = "contract/diff.rs"]
mod diff;
#[path = "contract/diff_tests.rs"]
mod diff_tests;
#[path = "contract/document.rs"]
mod document;
#[path = "contract/exceptions.rs"]
mod exceptions;
#[path = "contract/exceptions_tests.rs"]
mod exceptions_tests;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use check::{check_endpoint, check_event};
use document::Document;
use serde_json::Value;
use sha2::{Digest, Sha256};
use waha_api::ENDPOINTS;
use waha_types::{Shape, WireType};
use waha_ws::{DEFAULT_EVENTS, EVENT_MODELS, Envelope};

/// The version the pinned document describes.
const PINNED_VERSION: &str = "2026.10.1";

/// A path from the repository's root.
fn repo_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path)
}

/// A file in `tools/openapi/`.
fn openapi_file(name: &str) -> String {
    let path = repo_path("tools/openapi").join(name);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn pinned_json() -> Value {
    let text = openapi_file(&format!("{PINNED_VERSION}.json"));
    serde_json::from_str(&text).expect("the document is JSON")
}

/// AC1: the document parses and has the pinned version, and its SHA-256 is
/// the one the README gives.
#[test]
fn the_pinned_document_has_the_version_and_hash_the_readme_gives() {
    assert_eq!(pinned_json()["info"]["version"], PINNED_VERSION);

    let name = format!("{PINNED_VERSION}.json");
    let hash: String = Sha256::digest(openapi_file(&name))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // The line `shasum -a 256` prints, so a reader can compare the two.
    let line = format!("{hash}  {name}");
    assert!(
        openapi_file("README.md").contains(&line),
        "the README doesn't have: {line}"
    );
}

/// AC4: every endpoint and event matches the pinned document, apart from the
/// known gaps, and every known gap is still there (R3, R4, R5).
#[test]
fn waha_api_and_waha_ws_match_the_pinned_document() {
    let document = Document::new(pinned_json());
    let exceptions = exceptions::parse(&openapi_file("contract-exceptions.toml"))
        .expect("the exceptions are valid");
    let endpoints = ENDPOINTS
        .iter()
        .flat_map(|spec| check_endpoint(&document, spec));
    let events = EVENT_MODELS
        .iter()
        .flat_map(|model| check_event(&document, model, &Envelope::shape()));
    let findings: Vec<_> = endpoints.chain(events).collect();
    assert!(!ENDPOINTS.is_empty() && !EVENT_MODELS.is_empty());

    let outcome = exceptions::apply(findings, exceptions);
    assert!(
        outcome.is_clean(),
        "fix the code, or add a known gap to tools/openapi/contract-exceptions.toml:\n{outcome}"
    );
}

/// AC4: no subscribed event is left out of the check because it has no model.
#[test]
fn every_subscribed_event_with_a_webhook_schema_has_a_model() {
    let document = Document::new(pinned_json());
    let described: BTreeSet<&str> = DEFAULT_EVENTS
        .into_iter()
        .filter(|event| document.webhook_body(event).is_some())
        .collect();
    let checked: BTreeSet<&str> = EVENT_MODELS.iter().map(|model| model.event).collect();
    assert_eq!(checked, described);
    // The research says `message.waiting` is the one without a schema, and
    // the socket doesn't subscribe to it.
    assert_eq!(described.len(), DEFAULT_EVENTS.len());
    assert!(document.webhook_body("message.waiting").is_none());
}

/// The check compares the names in `wire_model!`, so they must be the ones
/// that serde reads.
#[test]
fn the_response_and_event_models_list_the_names_serde_reads() {
    fn compare(shape: &Shape, checked: &mut usize, wrong: &mut Vec<String>) {
        let models = match shape {
            Shape::Leaf => return,
            Shape::List(item) => return compare(item, checked, wrong),
            Shape::Object(model) => std::slice::from_ref(model),
            Shape::OneOf(models) => models,
        };
        for model in models {
            if let Some(decoded) = model.decoded {
                let decoded: BTreeSet<&str> = decoded.iter().copied().collect();
                let listed = model.fields.iter().map(|field| field.name.as_str());
                let listed: BTreeSet<&str> = listed.collect();
                *checked += 1;
                if listed != decoded {
                    wrong.push(format!(
                        "{}: {listed:?}, but serde: {decoded:?}",
                        model.name
                    ));
                }
            }
            for field in &model.fields {
                compare(&field.shape, checked, wrong);
            }
        }
    }
    let (mut checked, mut wrong) = (0, Vec::new());
    let responses = ENDPOINTS.iter().filter_map(|spec| spec.response);
    let payloads = EVENT_MODELS.iter().map(|model| model.payload);
    for shape in responses.chain(payloads).chain([Envelope::shape as _]) {
        compare(&shape(), &mut checked, &mut wrong);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(checked > 50, "only {checked} models were compared");
}
