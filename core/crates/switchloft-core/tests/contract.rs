//! The contract test (spec M1-07): `waha-api` and `waha-ws` against the
//! pinned WAHA OpenAPI document in `tools/openapi/`. It reads only local
//! files, so it needs no network and no Docker (R6).

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};

/// The version the pinned document describes.
const PINNED_VERSION: &str = "2026.10.1";

/// A file in `tools/openapi/`.
fn openapi_file(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tools/openapi")
        .join(name);
    fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

/// AC1: the document parses and has the pinned version, and its SHA-256 is
/// the one the README gives.
#[test]
fn the_pinned_document_has_the_version_and_hash_the_readme_gives() {
    let name = format!("{PINNED_VERSION}.json");
    let bytes = openapi_file(&name);
    let document: Value = serde_json::from_slice(&bytes).expect("the document is JSON");
    assert_eq!(document["info"]["version"], PINNED_VERSION);

    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let readme = String::from_utf8(openapi_file("README.md")).expect("the README is UTF-8");
    // The line `shasum -a 256` prints, so a reader can compare the two.
    let line = format!("{hash}  {name}");
    assert!(readme.contains(&line), "the README doesn't have: {line}");
}
