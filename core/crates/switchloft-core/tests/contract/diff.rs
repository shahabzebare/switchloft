//! What changed between two versions of WAHA's OpenAPI document, and which
//! endpoints and events of this app that touches (R7, R8).
//!
//! `examples/contract_diff.rs` is the command around it.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::{Map, Value};
use waha_api::ENDPOINTS;
use waha_ws::EVENT_MODELS;

/// Keys that only explain. WAHA rewrites them often, across almost every
/// endpoint, and no request or answer changes with them.
const TEXTS: [&str; 8] = [
    "description",
    "example",
    "examples",
    "externalDocs",
    "operationId",
    "summary",
    "tags",
    "title",
];

/// Keys whose value is an object with names that WAHA chose, so a key in it
/// isn't a keyword: a property can be called `description`.
const NAMED: [&str; 8] = [
    "content",
    "parameters",
    "paths",
    "properties",
    "requestBodies",
    "responses",
    "schemas",
    "webhooks",
];

/// The longest value that the summary shows.
const SHOWN_CHARS: usize = 160;

/// A place in the document, as the keys from the root.
type Place = Vec<String>;

/// An endpoint or event that this app uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    /// Such as `POST /api/sendText` or `message.any`.
    pub label: String,
    /// Where the document describes it.
    places: Vec<Place>,
}

impl Used {
    pub fn endpoint(method: &str, path: &str) -> Self {
        let place = |key: &str| ["paths", path, key].map(str::to_owned).to_vec();
        Self {
            label: format!("{method} {path}"),
            // Params can also be declared once for all methods of a path.
            places: vec![place(&method.to_ascii_lowercase()), place("parameters")],
        }
    }

    pub fn event(name: &str) -> Self {
        Self {
            label: name.to_owned(),
            places: vec![["webhooks", name].map(str::to_owned).to_vec()],
        }
    }
}

/// Every endpoint and event of `waha-api` and `waha-ws`.
pub fn used_by_the_app() -> Vec<Used> {
    let endpoints = ENDPOINTS
        .iter()
        .map(|spec| Used::endpoint(spec.method.as_str(), spec.path_template));
    let events = EVENT_MODELS.iter().map(|model| Used::event(model.event));
    endpoints.chain(events).collect()
}

/// One difference. `old` is missing for something new, `new` for something
/// removed.
struct Change {
    place: Place,
    old: Option<Value>,
    new: Option<Value>,
    /// Whether only a text or an example differs (see [`TEXTS`]).
    text: bool,
}

/// What changed for one endpoint or event.
struct Affected {
    label: String,
    /// Indexes into [`Report::changes`], apart from texts.
    changes: Vec<usize>,
    /// What those changes are in: names of shared schemas, or nothing for the
    /// endpoint or event itself.
    within: BTreeSet<String>,
}

/// The differences between two documents.
pub struct Report {
    old_version: String,
    new_version: String,
    changes: Vec<Change>,
    affected: Vec<Affected>,
    /// How many endpoints and events differ only in texts.
    only_texts: usize,
    used: usize,
}

impl Report {
    pub fn new(old: &Value, new: &Value, used: &[Used]) -> Self {
        let (old, new) = (normalized(old), normalized(new));
        let mut changes = Vec::new();
        compare(
            Some(&old),
            Some(&new),
            Context::default(),
            &mut Vec::new(),
            &mut changes,
        );
        let mut affected = Vec::new();
        let mut only_texts = 0;
        for one in used {
            let mut places: BTreeSet<Place> = one.places.iter().cloned().collect();
            for document in [&old, &new] {
                let nodes = one.places.iter().filter_map(|place| at(document, place));
                nodes.for_each(|node| collect_references(document, node, &mut places));
            }
            let touched: Vec<(usize, &Place)> = changes
                .iter()
                .enumerate()
                .filter_map(|(index, change)| {
                    let mut places = places.iter();
                    let place = places.find(|place| overlap(place, &change.place))?;
                    Some((index, place))
                })
                .collect();
            let real: Vec<(usize, &Place)> = touched
                .iter()
                .copied()
                .filter(|(index, _)| !changes[*index].text)
                .collect();
            if !real.is_empty() {
                affected.push(Affected {
                    label: one.label.clone(),
                    changes: real.iter().map(|(index, _)| *index).collect(),
                    within: real
                        .iter()
                        .filter(|(_, place)| !one.places.contains(place))
                        .filter_map(|(_, place)| place.last().cloned())
                        .collect(),
                });
            } else if !touched.is_empty() {
                only_texts += 1;
            }
        }
        Self {
            old_version: version(&old),
            new_version: version(&new),
            changes,
            affected,
            only_texts,
            used: used.len(),
        }
    }

    /// The labels of the endpoints and events that changed in more than
    /// their texts.
    pub fn changed(&self) -> Vec<&str> {
        self.affected.iter().map(|one| one.label.as_str()).collect()
    }

    /// The changes to what the app uses, as Markdown for a job summary.
    pub fn summary(&self) -> String {
        let mut lines = vec![format!(
            "## WAHA's OpenAPI document: {} → {}",
            code(&self.old_version),
            code(&self.new_version)
        )];
        lines.push(String::new());
        if self.affected.is_empty() {
            lines.push("**No endpoint or event we use changed.**".to_owned());
        } else {
            lines.push(format!(
                "**{} of the {} endpoints and events we use changed:**",
                self.affected.len(),
                self.used
            ));
            lines.push(String::new());
            for one in &self.affected {
                let within: Vec<String> = one.within.iter().map(|name| code(name)).collect();
                let within = if within.is_empty() {
                    String::new()
                } else {
                    format!(" (in {})", within.join(", "))
                };
                lines.push(format!("- {}{within}", code(&one.label)));
            }
            lines.push(String::new());
            lines.push("### What changed for them".to_owned());
            lines.push(String::new());
            let indexes = self.affected.iter().flat_map(|one| &one.changes);
            let indexes: BTreeSet<usize> = indexes.copied().collect();
            lines.extend(indexes.iter().map(|&index| self.changes[index].markdown()));
        }
        lines.push(String::new());
        if self.only_texts > 0 {
            lines.push(format!(
                "{} differ only in descriptions or examples, which doesn't count.",
                self.only_texts
            ));
        }
        lines.push(format!("The full diff has {} changes.", self.changes.len()));
        lines.push(String::new());
        lines.join("\n")
    }

    /// Every change, one per line.
    pub fn full(&self) -> String {
        self.changes.iter().fold(String::new(), |mut out, change| {
            let place = one_line(&change.place.join(" > "));
            // Writing to a `String` can't fail.
            let _ = match (&change.old, &change.new) {
                (Some(old), Some(new)) => writeln!(out, "~ {place}: {old} => {new}"),
                (Some(old), None) => writeln!(out, "- {place}: {old}"),
                (None, Some(new)) => writeln!(out, "+ {place}: {new}"),
                (None, None) => Ok(()),
            };
            out
        })
    }
}

impl Change {
    fn markdown(&self) -> String {
        let value = |value: &Value| code(&value.to_string());
        let what = match (&self.old, &self.new) {
            (Some(old), Some(new)) => format!("{} → {}", value(old), value(new)),
            (Some(old), None) => format!("removed, was {}", value(old)),
            (None, Some(new)) => format!("added {}", value(new)),
            (None, None) => String::new(),
        };
        format!("- {}: {what}", code(&self.place.join(" > ")))
    }
}

/// `text` as Markdown code on one line. The document comes from the network,
/// so it must not be able to end the code and write its own Markdown.
fn code(text: &str) -> String {
    let text = one_line(text).replace('`', "'");
    let mut shown: String = text.chars().take(SHOWN_CHARS).collect();
    if shown.len() < text.len() {
        shown.push('…');
    }
    format!("`{shown}`")
}

fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

fn version(document: &Value) -> String {
    let version = document.pointer("/info/version").and_then(Value::as_str);
    version.unwrap_or("unknown").to_owned()
}

/// Whether one place is the other, or is inside it.
fn overlap(one: &[String], other: &[String]) -> bool {
    one.iter().zip(other).all(|(a, b)| a == b)
}

fn at<'a>(document: &'a Value, place: &[String]) -> Option<&'a Value> {
    place.iter().try_fold(document, |node, key| node.get(key))
}

/// Adds every place that `node` refers to, directly or through another one.
fn collect_references(document: &Value, node: &Value, places: &mut BTreeSet<Place>) {
    match node {
        Value::Array(items) => {
            for item in items {
                collect_references(document, item, places);
            }
        }
        Value::Object(fields) => {
            let reference = fields.get("$ref").and_then(Value::as_str);
            if let Some(pointer) = reference.and_then(|text| text.strip_prefix("#/")) {
                let keys = pointer.split('/');
                let place: Place = keys
                    .map(|key| key.replace("~1", "/").replace("~0", "~"))
                    .collect();
                if places.insert(place.clone())
                    && let Some(target) = at(document, &place)
                {
                    collect_references(document, target, places);
                }
            }
            for value in fields.values() {
                collect_references(document, value, places);
            }
        }
        _ => {}
    }
}

/// What the keys of the value being compared mean.
#[derive(Debug, Clone, Copy, Default)]
struct Context {
    /// They are names, not OpenAPI keywords (see [`NAMED`]).
    names: bool,
    /// The value is inside a text.
    text: bool,
}

impl Context {
    fn of(self, key: &str) -> Self {
        Self {
            names: !self.names && NAMED.contains(&key),
            text: self.text || (!self.names && TEXTS.contains(&key)),
        }
    }
}

fn compare(
    old: Option<&Value>,
    new: Option<&Value>,
    context: Context,
    place: &mut Place,
    changes: &mut Vec<Change>,
) {
    if old == new {
        return;
    }
    if let (Some(Value::Object(old)), Some(Value::Object(new))) = (old, new) {
        let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        for key in keys {
            place.push(key.clone());
            compare(old.get(key), new.get(key), context.of(key), place, changes);
            place.pop();
        }
        return;
    }
    changes.push(Change {
        place: place.clone(),
        old: old.cloned(),
        new: new.cloned(),
        text: context.text,
    });
}

/// The document with what has no order sorted: object keys (serde_json keeps
/// them sorted), `required`, `enum`, and `parameters`, which become an object
/// by name.
fn normalized(node: &Value) -> Value {
    match node {
        Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
        Value::Object(fields) => {
            let fields = fields.iter();
            let fields = fields.map(|(key, value)| (key.clone(), normalized_field(key, value)));
            Value::Object(fields.collect())
        }
        other => other.clone(),
    }
}

fn normalized_field(key: &str, value: &Value) -> Value {
    let Value::Array(items) = value else {
        return normalized(value);
    };
    match key {
        "required" | "enum" => {
            let mut items = items.clone();
            items.sort_by_cached_key(Value::to_string);
            Value::Array(items)
        }
        "parameters" => {
            let named = items.iter().map(|item| {
                let text = |key: &str| item.get(key).and_then(Value::as_str);
                let name = match (text("in"), text("name")) {
                    (Some(place), Some(name)) => format!("{place} {name}"),
                    _ => text("$ref").unwrap_or("unnamed").to_owned(),
                };
                (name, normalized(item))
            });
            Value::Object(named.collect::<Map<String, Value>>())
        }
        _ => normalized(value),
    }
}
