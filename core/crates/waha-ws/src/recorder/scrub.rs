//! Replaces personal data in a captured payload (spec M3-01, R3).
//!
//! **Scrubbed by default.** The walk looks at each value's field name and
//! form. A value stays as it came only if the allow-list in [`allowed`] names
//! its field and its form, and a Unix time under a field that holds one is
//! kept, moved (below). Everything else is replaced by a placeholder of the
//! same JSON type, so a field WAHA adds tomorrow is scrubbed too:
//! - a phone number or LID becomes a fake number of the same length that
//!   starts with `000`, and the same one everywhere in the run: in ids, full
//!   message ids, object keys, `@` mentions, free text, vCards and JSON
//!   inside strings. Ids keep their suffix and device number;
//! - text becomes filler words. WhatsApp's formatting markers, line breaks and
//!   mentions stay. Equal texts stay equal (`textA lorem`), so a reply still
//!   quotes its message and a vote still names its option;
//! - message ids, URLs, file names, base64, hex, coordinates and any other
//!   number become short placeholders;
//! - `true`, `false`, `null` and empty strings stay: they identify nobody.
//!
//! **Fakes are counters, never hashes.** There are few enough phone numbers
//! to hash them all and look one up, so a hash would not hide anything. The
//! order in which values were first seen is all a fake says.
//!
//! **Times move back together.** A run moves every time it keeps back by one
//! [`TimeShift`] of 400 to 4,000 days, drawn from the operating system when
//! it starts and never written anywhere ([`times`]). The order of messages
//! and the gaps between them stay; their real date and time of day don't. A
//! time that the shift would move before 2009 becomes 0.
//!
//! **Field names stay**, because finding them is what the captures are for.
//! [`field_names`] says which keys are field names, and which names of people
//! can still pass for one. Any other key is replaced: an id by its fake, the
//! rest by `key-A`, which no field is called. So is every key in `metadata`,
//! which the session's owner writes. In JSON inside a string, which an engine
//! or anyone may have written, only known field names stay, and its values
//! are all scrubbed.

mod allowed;
mod field_names;
mod times;

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use field_names::FieldNames;

pub(super) use allowed::is_version;
pub use times::NoRandomness;
pub(crate) use times::TimeShift;

/// How many digits in a row make a phone number or LID (R5).
const MIN_NUMBER_DIGITS: usize = 6;

/// The id suffixes WAHA documents (research receiving §6).
const SUFFIXES: [&str; 6] = [
    "c.us",
    "s.whatsapp.net",
    "lid",
    "g.us",
    "newsletter",
    "broadcast",
];

/// `status@broadcast`, the one id without a number.
const STATUS_CHAT: &str = "status@broadcast";

const URL: &str = "https://example.invalid/file";
const ISO_TIME: &str = "2026-01-01T00:00:00Z";
const DATA_URI: &str = "data:application/octet-stream;base64,AAAA";
/// Three zero bytes in base64.
const BASE64: &str = "AAAA";
/// The same after the first bytes of every JPEG, so a thumbnail is still
/// recognisable as one.
const BASE64_JPEG: &str = "/9j/AAAA";
const HEX: &str = "00000000";
const EMOJI: &str = "👍";
const S3: &str = "placeholder";

/// The words of a scrubbed text after its first one.
const FILLER: [&str; 8] = [
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
];

/// Fields that hold a bare message id (research receiving §4). An id in
/// WhatsApp's usual form is recognised under any name.
const MESSAGE_ID_FIELDS: [&str; 5] = [
    "id",
    "ID",
    "messageId",
    "editedMessageId",
    "revokedMessageId",
];

const FILE_NAME_FIELDS: [&str; 3] = ["filename", "fileName", "FileName"];

/// The extensions a file name keeps.
const EXTENSIONS: [&str; 22] = [
    "csv", "doc", "docx", "gif", "jpeg", "jpg", "m4a", "mov", "mp3", "mp4", "oga", "ogg", "opus",
    "pdf", "png", "ppt", "pptx", "txt", "webp", "xls", "xlsx", "zip",
];

/// How many items of a list of bytes are kept, as zeros.
const BYTES_KEPT: usize = 3;

/// How deep JSON inside strings inside JSON is followed. Deeper, the string
/// is scrubbed as text. Each level may nest 128 deep, so this bounds the stack.
const MAX_NESTED: u8 = 3;

/// The longest fake number or message id. Real ones are far shorter; text
/// with more digits in a row than this is not a number.
const MAX_ID_LEN: usize = 64;

/// Replaces personal data, the same way for everything one value scrubs: use
/// one for a whole run. It holds what it replaced and its time shift in
/// memory, so `Debug` prints nothing of them.
pub struct Scrubber {
    shift: TimeShift,
    numbers: Numbers,
    message_ids: Sequence,
    event_ids: Sequence,
    texts: Sequence,
    keys: Sequence,
}

impl std::fmt::Debug for Scrubber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scrubber").finish_non_exhaustive()
    }
}

/// Where a value is.
#[derive(Clone, Copy, Default)]
struct Place<'a> {
    /// The field it is under; the items of a list are under the list's.
    /// `None` at the top and where field names mean nothing.
    field: Option<&'a str>,
    /// Whose words it is in.
    words: Words,
    /// How many JSON strings it is inside.
    nested: u8,
}

/// Who wrote the keys around a value.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Words {
    /// WAHA or the engine: field names stay, and say what a value may be.
    #[default]
    Payload,
    /// JSON inside a string, which an engine or anyone may have written. Known
    /// field names stay, but allow no value.
    Typed,
    /// `metadata`, which the session's owner writes: every key is replaced.
    Owner,
}

impl Scrubber {
    /// A scrubber for one run, which has seen nothing yet. Its time shift
    /// comes from the operating system's randomness.
    ///
    /// # Errors
    ///
    /// [`NoRandomness`] if the operating system has none to give.
    pub fn new() -> Result<Self, NoRandomness> {
        Ok(Self::with_shift(TimeShift::random()?))
    }

    /// A scrubber that moves times by `shift`: the tests choose theirs.
    pub(crate) fn with_shift(shift: TimeShift) -> Self {
        Self {
            shift,
            numbers: Numbers::default(),
            message_ids: Sequence::default(),
            event_ids: Sequence::default(),
            texts: Sequence::default(),
            keys: Sequence::default(),
        }
    }

    /// `value` without its personal data.
    pub fn scrub(&mut self, value: Value) -> Value {
        self.value(Place::default(), value)
    }

    /// `ms`, a Unix time in milliseconds, moved back like every time this
    /// scrubber keeps, or `None` if it isn't one before or after.
    pub(super) fn millis(&self, ms: i64) -> Option<i64> {
        self.shift.millis(ms)
    }

    fn value(&mut self, place: Place<'_>, value: Value) -> Value {
        match value {
            Value::Null | Value::Bool(_) => value,
            Value::Number(number) => {
                let kept = place.field.and_then(|field| {
                    if allowed::is_time(field) {
                        self.shift.time(&number)
                    } else {
                        allowed::number(field, &number)
                    }
                });
                if let Some(kept) = kept {
                    Value::Number(kept)
                } else if number.is_f64() {
                    json!(0.0)
                } else {
                    json!(0)
                }
            }
            Value::String(text) => Value::String(self.string(place, &text)),
            Value::Array(items) => {
                // A long list of numbers is bytes or samples.
                let kept = if items.iter().all(Value::is_number) {
                    BYTES_KEPT
                } else {
                    usize::MAX
                };
                let items = items.into_iter().take(kept);
                Value::Array(items.map(|item| self.value(place, item)).collect())
            }
            Value::Object(map) => Value::Object(self.object(place, map)),
        }
    }

    fn object(&mut self, place: Place<'_>, map: Map<String, Value>) -> Map<String, Value> {
        if is_typed_array(&map) {
            let kept = map.len().min(BYTES_KEPT);
            return (0..kept).map(|n| (n.to_string(), json!(0))).collect();
        }
        let words = place.words;
        let field_names = match words {
            Words::Payload => Some(FieldNames::of(map.keys())),
            Words::Typed => Some(FieldNames::known_only()),
            Words::Owner => None,
        };
        let in_s3 = place.field == Some("s3");
        let mut out = Map::new();
        for (key, item) in map {
            let in_payload = words == Words::Payload;
            // A key that loses its name loses what its name allowed.
            let keeps_name = keeps_name(&key, field_names.as_ref(), in_payload);
            let inner = Place {
                field: (in_payload && keeps_name).then_some(key.as_str()),
                // The owner's own, wherever it is and whoever wrote it there.
                words: if key == "metadata" {
                    Words::Owner
                } else {
                    words
                },
                nested: place.nested,
            };
            let scrubbed = if in_s3 && item.is_string() {
                json!(S3)
            } else if is_key_header(&key) && !item.is_null() {
                json!(waha_types::redact::REDACTED)
            } else {
                self.value(inner, item)
            };
            let mut name = self.key(&key, field_names.as_ref(), in_payload);
            // Ids of a few digits can share a fake; no entry may get lost.
            if out.contains_key(&name) {
                name = self.placeholder_key(&key);
            }
            out.insert(name, scrubbed);
        }
        out
    }

    /// An object's key: a field name as it is, an id mapped, anything else a
    /// placeholder. `field_names` is `None` where every key is replaced. The
    /// key header keeps its name only where WAHA writes it (`in_payload`), in
    /// the form `just check-fixtures` knows.
    fn key(&mut self, key: &str, field_names: Option<&FieldNames>, in_payload: bool) -> String {
        if keeps_name(key, field_names, in_payload) {
            return key.to_owned();
        }
        let short_number = is_digits(key) && key.len() < MIN_NUMBER_DIGITS;
        if !short_number && let Some(id) = self.id(key) {
            return id;
        }
        self.placeholder_key(key)
    }

    /// One per key. Its dash keeps it apart from every field name.
    fn placeholder_key(&mut self, key: &str) -> String {
        format!("key-{}", letters(self.keys.index(key)))
    }

    /// A string by its form. The order matters: the more specific forms come
    /// first, and free text takes what is left.
    fn string(&mut self, place: Place<'_>, text: &str) -> String {
        if text.is_empty() || place.field.is_some_and(|f| allowed::text(f, text)) {
            return text.to_owned();
        }
        if let Some(scrubbed) = self.nested_json(place, text) {
            return scrubbed;
        }
        if text.to_ascii_uppercase().contains("BEGIN:VCARD") {
            return self.vcard(text);
        }
        if let Some(id) = self.id(text) {
            return id;
        }
        let in_field = |fields: &[&str]| place.field.is_some_and(|f| fields.contains(&f));
        if in_field(&MESSAGE_ID_FIELDS) && is_id_token(text) {
            return self.message_id(text);
        }
        if let Some(placeholder) = fixed_placeholder(text) {
            return placeholder.to_owned();
        }
        if in_field(&FILE_NAME_FIELDS) {
            return self.file_name(text);
        }
        self.text(text)
    }

    /// A JSON list or object inside a string, scrubbed and written back.
    fn nested_json(&mut self, place: Place<'_>, text: &str) -> Option<String> {
        if place.nested >= MAX_NESTED || !text.trim_start().starts_with(['{', '[']) {
            return None;
        }
        let value: Value = serde_json::from_str(text).ok()?;
        let inside = Place {
            field: None,
            // The owner's `metadata` stays theirs inside a string too.
            words: match place.words {
                Words::Owner => Words::Owner,
                Words::Payload | Words::Typed => Words::Typed,
            },
            nested: place.nested + 1,
        };
        Some(self.value(inside, value).to_string())
    }

    // ---- ids ------------------------------------------------------------

    /// `text` mapped, if all of it is an id.
    fn id(&mut self, text: &str) -> Option<String> {
        if is_digits(text) {
            return Some(self.numbers.fake(text));
        }
        if let Some(ulid) = text.strip_prefix("evt_")
            && (10..=32).contains(&ulid.len())
            && ulid.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            let n = self.event_ids.index(ulid) + 1;
            return Some(format!("evt_{n:0>width$}", width = ulid.len()));
        }
        if is_hex_message_id(text) {
            return Some(self.message_id(text));
        }
        self.jid(text).or_else(|| self.full_message_id(text))
    }

    /// `<number>@<suffix>`, also with a device (`:12`) or as an old group id
    /// (`<creator's phone>-<time>@g.us`).
    fn jid(&mut self, text: &str) -> Option<String> {
        if text == STATUS_CHAT {
            return Some(text.to_owned());
        }
        let (user, suffix) = text.rsplit_once('@')?;
        let numbers = user
            .rsplit_once(':')
            .filter(|(_, device)| is_device(device))
            .map_or(user, |(numbers, _)| numbers);
        if !SUFFIXES.contains(&suffix) || !numbers.split('-').all(is_digits) {
            return None;
        }
        let fakes: Vec<String> = numbers
            .split('-')
            .map(|number| self.numbers.fake(number))
            .collect();
        Some(format!("{}{}", fakes.join("-"), &text[numbers.len()..]))
    }

    /// `{fromMe}_{chat}_{bare id}[_{participant}]` (research receiving §6).
    fn full_message_id(&mut self, text: &str) -> Option<String> {
        let (from_me, rest) = text.split_once('_')?;
        if !matches!(from_me, "true" | "false") {
            return None;
        }
        let (chat, tail) = rest.split_once('_')?;
        let (bare, participant) = match tail.rsplit_once('_') {
            Some((bare, participant)) if participant.contains('@') => (bare, Some(participant)),
            _ => (tail, None),
        };
        if bare.is_empty() || bare.contains(|c: char| c.is_whitespace() || c == '@') {
            return None;
        }
        let chat = self.jid(chat)?;
        let participant = match participant {
            Some(participant) => format!("_{}", self.jid(participant)?),
            None => String::new(),
        };
        let bare = self.message_id(bare);
        Some(format!("{from_me}_{chat}_{bare}{participant}"))
    }

    /// A bare message id: `AAA…` and a counter, as long as the real one. Five
    /// digits at most, so it never looks like a phone number.
    fn message_id(&mut self, bare: &str) -> String {
        const DIGITS: usize = 5;
        let len = bare.chars().count().min(MAX_ID_LEN);
        match len.checked_sub(DIGITS) {
            Some(padding) if padding > 0 => {
                let n = (self.message_ids.index(bare) + 1) % 100_000;
                format!("{}{n:0>DIGITS$}", "A".repeat(padding))
            }
            _ => "A".repeat(len),
        }
    }

    // ---- text -----------------------------------------------------------

    /// A small valid vCard with the mapped phone numbers of the real one.
    fn vcard(&mut self, text: &str) -> String {
        const MAX_NUMBERS: usize = 5;
        const MAX_DIGITS: usize = 20;
        let mut card = format!("BEGIN:VCARD\nVERSION:3.0\nFN:{}\n", self.first_word(text));
        let digits = |text: &str| -> String {
            text.chars()
                .filter(char::is_ascii_digit)
                .take(MAX_DIGITS)
                .collect()
        };
        let numbers = text.lines().filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            let mut params = name.split(';');
            // `item1.TEL` is a grouped `TEL`.
            let property = params.next()?.rsplit('.').next()?;
            if !property.eq_ignore_ascii_case("TEL") {
                return None;
            }
            let waid = params.find_map(|param| {
                let (key, value) = param.split_once('=')?;
                key.eq_ignore_ascii_case("waid").then(|| digits(value))
            });
            Some((waid.is_some(), waid.unwrap_or_else(|| digits(value))))
        });
        for (is_waid, number) in numbers.filter(|(_, n)| !n.is_empty()).take(MAX_NUMBERS) {
            let fake = self.numbers.fake(&number);
            let waid = if is_waid {
                format!(";waid={fake}")
            } else {
                String::new()
            };
            card.push_str(&format!("TEL;type=CELL{waid}:+{fake}\n"));
        }
        card.push_str("END:VCARD");
        card
    }

    fn file_name(&mut self, text: &str) -> String {
        let name = self.first_word(text);
        let extension = text
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .filter(|extension| EXTENSIONS.contains(&extension.as_str()));
        match extension {
            Some(extension) => format!("{name}.{extension}"),
            None => name,
        }
    }

    /// The first word of a scrubbed text: one per text, so equal texts stay
    /// equal. Letters, not digits, so that it never runs into a fake number.
    fn first_word(&mut self, text: &str) -> String {
        format!("text{}", letters(self.texts.index(text)))
    }

    /// Free text. What comes out is made only of filler words, the markers
    /// below, fake numbers and placeholders, whatever goes in.
    fn text(&mut self, text: &str) -> String {
        let mut out = String::new();
        let mut words = 0;
        let mut list_items = 0;
        let mut in_word = false;
        let mut line_start = true;
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let at_line_start = std::mem::take(&mut line_start);
            if at_line_start && let Some((marker, len)) = line_marker(rest, &mut list_items) {
                out.push_str(&marker);
                rest = &rest[len..];
            } else if let Some((number, len)) = self.number_in_text(rest) {
                push_word(&mut out, &number);
                in_word = false;
                rest = &rest[len..];
            } else if !in_word && let Some(len) = url_len(rest) {
                push_word(&mut out, URL);
                rest = &rest[len..];
            } else {
                rest = &rest[c.len_utf8()..];
                match c {
                    '\n' => {
                        out.push('\n');
                        line_start = true;
                        in_word = false;
                    }
                    '*' | '_' | '~' | '`' => {
                        out.push(c);
                        in_word = false;
                    }
                    _ if c.is_whitespace() => {
                        out.push(' ');
                        in_word = false;
                    }
                    _ if in_word => {}
                    _ => {
                        let tail = rest.find(is_word_end).unwrap_or(rest.len());
                        if is_emoji(c) && rest[..tail].chars().all(is_emoji) {
                            out.push_str(EMOJI);
                            rest = &rest[tail..];
                            continue;
                        }
                        match words {
                            0 => push_word(&mut out, &self.first_word(text)),
                            n => push_word(&mut out, FILLER[(n - 1) % FILLER.len()]),
                        }
                        words += 1;
                        in_word = true;
                    }
                }
            }
        }
        out
    }

    /// A phone number or LID at the start of `rest`, with the `@` of a mention
    /// or a `+` before it and the rest of an id after it. Returns it mapped,
    /// and how long it was.
    fn number_in_text(&mut self, rest: &str) -> Option<(String, usize)> {
        let sign = usize::from(rest.starts_with(['@', '+']));
        let digits = digits_len(&rest[sign..]);
        if digits < MIN_NUMBER_DIGITS {
            return None;
        }
        let end = sign + digits;
        let fake = self.numbers.fake(&rest[sign..end]);
        let tail = jid_tail(&rest[end..]);
        Some((format!("{}{fake}{tail}", &rest[..sign]), end + tail.len()))
    }
}

/// Fake numbers: a counter for each length.
#[derive(Default)]
struct Numbers {
    fakes: HashMap<String, String>,
    used: HashMap<usize, u64>,
}

impl Numbers {
    /// The fake for `digits`: as long, starting with `000`. No country code
    /// starts with 0. The few numbers too short to be real (a fake of four
    /// digits has one to count with) can share one.
    fn fake(&mut self, digits: &str) -> String {
        if let Some(fake) = self.fakes.get(digits) {
            return fake.clone();
        }
        let len = digits.len().min(MAX_ID_LEN);
        let used = self.used.entry(len).or_insert(0);
        *used += 1;
        let room = u32::try_from(len.saturating_sub(3)).unwrap_or(u32::MAX);
        let n = 10_u64.checked_pow(room).map_or(*used, |end| *used % end);
        let fake = format!("{n:0>len$}");
        self.fakes.insert(digits.to_owned(), fake.clone());
        fake
    }
}

/// Numbers texts in the order they were first seen, from 0.
#[derive(Default)]
struct Sequence(HashMap<String, usize>);

impl Sequence {
    fn index(&mut self, text: &str) -> usize {
        if let Some(&index) = self.0.get(text) {
            return index;
        }
        let index = self.0.len();
        self.0.insert(text.to_owned(), index);
        index
    }
}

/// Whether an object's `key` stays as it is: a field name, or the key header
/// where WAHA writes it. `field_names` is `None` where every key is replaced.
fn keeps_name(key: &str, field_names: Option<&FieldNames>, in_payload: bool) -> bool {
    let is_kept_header = in_payload && is_key_header(key);
    field_names.is_some_and(|names| names.contains(key) || is_kept_header)
}

/// `A` to `Z`, then `AA`, `AB`, and so on.
fn letters(index: usize) -> String {
    const LETTERS: &[u8; 26] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = Vec::new();
    let mut n = index + 1;
    while n > 0 {
        n -= 1;
        out.push(char::from(LETTERS[n % LETTERS.len()]));
        n /= LETTERS.len();
    }
    out.iter().rev().collect()
}

// ---- forms ------------------------------------------------------------------

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// How many ASCII digits `text` starts with.
fn digits_len(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

/// How many ASCII digits `text` has anywhere.
fn count_digits(text: &str) -> usize {
    text.bytes().filter(u8::is_ascii_digit).count()
}

/// The device number in `123:12@s.whatsapp.net`.
fn is_device(text: &str) -> bool {
    text.len() <= 3 && is_digits(text)
}

/// What follows the number of an id in text: `@lid` or `:12@s.whatsapp.net`.
/// Empty if this isn't an id.
fn jid_tail(rest: &str) -> &str {
    let device = match rest.strip_prefix(':').map(digits_len) {
        Some(len @ 1..=3) => len + 1,
        _ => 0,
    };
    let Some(after_at) = rest[device..].strip_prefix('@') else {
        return "";
    };
    SUFFIXES
        .iter()
        .find(|suffix| {
            after_at.strip_prefix(**suffix).is_some_and(|after| {
                !after.starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_')
            })
        })
        .map_or("", |suffix| &rest[..device + 1 + suffix.len()])
}

/// The header with the API key, in any spelling of its name.
fn is_key_header(key: &str) -> bool {
    key.eq_ignore_ascii_case("x-api-key")
}

/// `3EB0C767D097B7C7C030`: how WhatsApp's own message and call ids look.
fn is_hex_message_id(text: &str) -> bool {
    (12..=40).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
}

/// One word long enough to be a message id.
fn is_id_token(text: &str) -> bool {
    (8..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `{"0": 255, "1": 216, …}`: a `Uint8Array` as `JSON.stringify` writes it.
fn is_typed_array(map: &Map<String, Value>) -> bool {
    !map.is_empty()
        && map.values().all(Value::is_number)
        && (0..map.len()).all(|n| map.contains_key(&n.to_string()))
}

/// The placeholder for a string whose form says what it is.
fn fixed_placeholder(text: &str) -> Option<&'static str> {
    if text.contains(char::is_whitespace) {
        return is_iso_time(text).then_some(ISO_TIME);
    }
    if is_decimal(text) {
        return Some("0.0");
    }
    if text
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && is_hex(hex))
    {
        return Some("#000000");
    }
    if is_iso_time(text) {
        return Some(ISO_TIME);
    }
    if text
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("data:"))
    {
        return Some(DATA_URI);
    }
    if is_url(text) {
        return Some(URL);
    }
    let is_base64 = text.len() >= 24
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=-_".contains(&b));
    if !is_base64 {
        None
    } else if text.len() >= 32 && is_hex(text) {
        Some(HEX)
    } else if text.starts_with("/9j/") {
        Some(BASE64_JPEG)
    } else {
        Some(BASE64)
    }
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `36.191113` or `-44.5`.
fn is_decimal(text: &str) -> bool {
    text.strip_prefix('-')
        .unwrap_or(text)
        .split_once('.')
        .is_some_and(|(whole, fraction)| is_digits(whole) && is_digits(fraction))
}

/// `2026-12-16T23:17:05+03:00`, in any precision.
fn is_iso_time(text: &str) -> bool {
    const FORM: &[u8; 16] = b"0000-00-00T00:00";
    let bytes = text.as_bytes();
    bytes.len() >= FORM.len()
        && FORM.iter().zip(bytes).all(|(form, byte)| match form {
            b'0' => byte.is_ascii_digit(),
            b'T' => matches!(byte, b'T' | b' '),
            _ => byte == form,
        })
        && bytes[FORM.len()..]
            .iter()
            .all(|b| b.is_ascii_digit() || b":.+-Z".contains(b))
}

/// Any `scheme://`.
fn is_url(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
    })
}

/// The length of the link at the start of `rest`, without the formatting
/// markers that close behind it.
fn url_len(rest: &str) -> Option<usize> {
    ["https://", "http://"]
        .iter()
        .find(|scheme| {
            rest.get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        })
        .map(|_| {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            rest[..end].trim_end_matches(['*', '_', '~', '`']).len()
        })
}

/// WhatsApp's markers at the start of a line: a quote, a bullet or a list
/// number. A list is numbered again, because a number can be typed as one.
fn line_marker(rest: &str, list_items: &mut usize) -> Option<(String, usize)> {
    for marker in ["> ", "- "] {
        if rest.starts_with(marker) {
            return Some((marker.to_owned(), marker.len()));
        }
    }
    let digits = digits_len(rest);
    if !(1..=2).contains(&digits) || !rest[digits..].starts_with(". ") {
        return None;
    }
    *list_items = (*list_items + 1).min(99);
    Some((format!("{list_items}. "), digits + 2))
}

/// Appends a word or number, with a space if it would run into the last one.
fn push_word(out: &mut String, word: &str) {
    let both = |c: char| c.is_alphanumeric();
    if out.ends_with(both) && word.starts_with(both) {
        out.push(' ');
    }
    out.push_str(word);
}

/// Where a word ends for the emoji check.
fn is_word_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '*' | '_' | '~' | '`')
}

/// A symbol outside the alphabets: an emoji or a part of one.
fn is_emoji(c: char) -> bool {
    c >= '\u{2000}' && !c.is_alphanumeric()
}

#[cfg(test)]
mod tests;
