//! Reads an OpenAPI document: operations, webhooks, and object schemas with
//! `$ref`, `allOf`, `oneOf` and `anyOf` resolved.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;

use serde_json::Value;

/// How many `$ref`s or nested compositions are followed, so that a document
/// that refers to itself can't loop.
const MAX_DEPTH: usize = 32;

/// A parsed OpenAPI document.
pub struct Document(Value);

/// One object that a schema accepts.
#[derive(Debug, Clone, Default)]
pub struct Object<'a> {
    pub properties: BTreeMap<&'a str, &'a Value>,
    pub required: BTreeSet<&'a str>,
}

impl Document {
    pub fn new(document: Value) -> Self {
        Self(document)
    }

    /// What the document says about `path`, by method.
    pub fn path(&self, path: &str) -> Option<&Value> {
        self.0.get("paths")?.get(path)
    }

    /// The names of the query params that `operation` on `path_item` takes.
    pub fn query_params<'a>(
        &'a self,
        path_item: &'a Value,
        operation: &'a Value,
    ) -> BTreeSet<&'a str> {
        [path_item, operation]
            .into_iter()
            .filter_map(|node| node.get("parameters")?.as_array())
            .flatten()
            .map(|parameter| self.resolve(parameter))
            .filter(|parameter| parameter["in"] == "query")
            .filter_map(|parameter| parameter["name"].as_str())
            .collect()
    }

    /// The schema of the JSON that `operation` takes.
    pub fn request<'a>(&'a self, operation: &'a Value) -> Option<&'a Value> {
        json_schema(self.resolve(operation.get("requestBody")?))
    }

    /// The schema of the JSON that `operation` answers with on success.
    pub fn response<'a>(&'a self, operation: &'a Value) -> Option<&'a Value> {
        let responses = operation.get("responses")?.as_object()?;
        responses
            .iter()
            .filter(|(status, _)| status.starts_with('2'))
            .find_map(|(_, response)| json_schema(self.resolve(response)))
    }

    /// The schema of the JSON that WAHA posts for `event`.
    pub fn webhook_body(&self, event: &str) -> Option<&Value> {
        self.request(self.0.get("webhooks")?.get(event)?.get("post")?)
    }

    /// The schema of the items, when `schema` is an array.
    pub fn items<'a>(&'a self, schema: &'a Value) -> Option<&'a Value> {
        self.resolve(schema).get("items")
    }

    /// Whether `schema` names a field of an object, or of the objects in a
    /// list.
    pub fn has_fields(&self, schema: &Value) -> bool {
        let nested = iter::successors(Some(schema), |schema| self.items(schema));
        let mut objects = nested
            .take(MAX_DEPTH)
            .flat_map(|schema| self.objects(schema));
        objects.any(|object| !object.properties.is_empty())
    }

    /// Every object that `schema` accepts: one for each choice of `oneOf` and
    /// `anyOf`. A schema that isn't an object gives one without properties.
    pub fn objects<'a>(&'a self, schema: &'a Value) -> Vec<Object<'a>> {
        self.objects_within(schema, MAX_DEPTH)
    }

    fn objects_within<'a>(&'a self, schema: &'a Value, depth: usize) -> Vec<Object<'a>> {
        let schema = self.resolve(schema);
        let mut own = Object::default();
        if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
            own.properties.extend(
                properties
                    .iter()
                    .map(|(name, value)| (name.as_str(), value)),
            );
        }
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            own.required
                .extend(required.iter().filter_map(Value::as_str));
        }
        let mut objects = vec![own];
        let Some(depth) = depth.checked_sub(1) else {
            return objects;
        };
        let parts = |key: &str| {
            schema
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        // Every part applies, so each choice so far is joined with each
        // choice of the part.
        for part in parts("allOf") {
            objects = join(&objects, &self.objects_within(part, depth));
        }
        for key in ["oneOf", "anyOf"] {
            let choices: Vec<Object<'_>> = parts(key)
                .flat_map(|part| self.objects_within(part, depth))
                .collect();
            if !choices.is_empty() {
                objects = join(&objects, &choices);
            }
        }
        objects
    }

    /// `node`, or what its `$ref` points at.
    fn resolve<'a>(&'a self, mut node: &'a Value) -> &'a Value {
        for _ in 0..MAX_DEPTH {
            let Some(target) = node
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| self.0.pointer(reference.strip_prefix('#')?))
            else {
                break;
            };
            node = target;
        }
        node
    }
}

/// The schema under `content` for JSON.
fn json_schema(node: &Value) -> Option<&Value> {
    node.get("content")?.get("application/json")?.get("schema")
}

fn join<'a>(left: &[Object<'a>], right: &[Object<'a>]) -> Vec<Object<'a>> {
    let pairs = left
        .iter()
        .flat_map(|one| right.iter().map(move |other| (one, other)));
    pairs
        .map(|(one, other)| {
            let mut both = one.clone();
            both.properties.extend(&other.properties);
            both.required.extend(&other.required);
            both
        })
        .collect()
}
