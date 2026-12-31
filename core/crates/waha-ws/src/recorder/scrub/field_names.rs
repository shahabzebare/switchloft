//! Which object keys are field names (spec M3-01, R3).
//!
//! Field names stay, because finding them is what the captures are for. But a
//! map can also be keyed by people, and `alice` or `AliceSmith` looks like a
//! field name too. So a key stays only if it has the form of one ([`words`])
//! and one of these holds:
//! - it is **known**: each of its words is in [`WORDS`]. `pollCreationMessage`
//!   stays wherever it is;
//! - it is unknown, but **most fields of the same object are known**, at least
//!   two, and it starts as they do, with a capital or without. In a message,
//!   `wobbleMode` is a field nobody has documented; in a map of its own, it
//!   could be anybody.
//!
//! So two kinds of names can stay: one that is also a technical word (`Page`),
//! and one among mostly known fields (`{"id": …, "name": …, "alice": …}`). The
//! owner's review looks for them (`docs/fixtures.md`).

use std::collections::HashSet;
use std::sync::LazyLock;

use super::{count_digits, is_digits};

/// The longest field name.
const MAX_LEN: usize = 40;

/// How many digits a field name may have, as `sha256` or `h264` do. Fewer than
/// the four last ones of a phone number.
const MAX_DIGITS: usize = 3;

/// How many known fields an object needs before it vouches for another one.
const MIN_KNOWN: usize = 2;

/// How long an unknown word may be. One of ten digits or more in base32 is
/// longer.
const WORD_LEN: std::ops::RangeInclusive<usize> = 3..=12;

/// How many consonants in a row an unknown word may have (`length`).
const MAX_CONSONANTS: usize = 4;

/// The words of known field names: those of the fixtures, of the pinned
/// OpenAPI document and of `docs/research/`, and general words for what else
/// WhatsApp's messages hold. A word here says nothing about what WAHA sends.
/// It only says that the word itself identifies nobody. Some words are also
/// names, such as `page`, `star`, `lottie`, `long`, `ping`, `blue`, `ai` and
/// `banner`: they are here because a field needs them, and such a name stays
/// as a key, also in JSON typed inside a string. Others, such as `mark`, `max`
/// and `will`, stay out.
///
/// If a capture shows `key-A` where a field name should be, add its words.
const WORDS: &str = "
about accept accepted accessibility account accuracy ack action actions active activity ad
add added address addressbook addressing admin admins ads after ai album allow allowed alt
animated annotations announce announcement answer answers api app approval approximate apps
archive archived argb array as assigned associated at attachment attempts attribution attrs
audio authenticator author auto avatar background banner bare base64 be before binary biz
blocked blue body book bot broadcast browser bucket buffer business button buttons by bytes
cache call caller calls campaign can cancel canceled canonical capping caption card cards
carousel categories category challenge change changed changes channels chat chats check
child children cipher ciphertext client closed code color commands comment community
completed config connection contact contacts container content context control conversation
conversations conversion convert copy correct count countries create created creation
creator credentials current cursor custom cycle data date debug decline default definition
degrees delay delete deleted delivered demote deprecated desc description destination details
device direct direction disabled disappearing disclaimer display distribution dm document download
duration dynamic edit edited edits emoji empty enabled enc encrypted end ends enforcement
engine enterprise entries entry environment ephemeral error event events exists expiration
expire expires expiry extended extension extensions external extra failure fallback field
fields file filehash filename filter first flag flags flow font footer force format
formatted forward forwarded forwarding frame frames frequently fresh from full general gif
gows gp2 group groups guest guests h264 handle has hash hashes hd header headers height hex
hidden high highlight history hmac hosted hours icon id identifier ids ignore image img in
inbox incognito index info initial initiator instance interactive interval invalidated
invite invited invoice invoke invoked ip is item items iv jid jids join joined jpeg jpg json
keep key keys kind known label labels language last lat latency latest latitude leave left
length lengths level lid limit link linked list lists live lng local locale location locked
log logout long longitude lookup lottie matched md me media mediatype member members
membership memory mention mentioned mentions merge message messages meta metadata meters
method mid mime mimetype mismatch mms mode modified modify mp4 ms msg msgs multi multicast
multiple mute muted mv my name native new newsletter next no node non normalized not note
notification notify noweb number object of off offset ok on once online only open option
options or order organization original ote other outgoing over own owner p2p pack padding
page pagination parameters params parent participant participants parts password past path
payload payment pdf pending permission persistent phash phone phones photo picture pin ping
pinned placeholder platform play playback played plugin pn png point points policy poll port
position pre presence presences prev preview previous private product profile progress
promote protocol provider proxy ptt ptv public purge push pushname quality query question
queue quota quoted raw reachout reaction reactions read reason receipt received recent
recipient recipients record recording recv ref reference regexp reject remote remove removed
replace replies reply report reporting request requester requests required requires reshared
resolution response restrict result results retries retry revision revoke revoked role row
rows rp rules s3 safety scan scans scheduled scheme score search seconds secret secrets
section sections seen selectable selected selection self send sender senders sent sequence
serialized server service session set setting sha sha256 share shared short sidecar signal
signature silence simple single size small smb snapshot sort source spam speed stage
standalone stanza star start state static status statuses sticker stickers stop stopping
storage store stream streaming strict string stub style sub subgroup subgroups subject
subscribers subscription subtype success suggestions super support suspended sync system t
tab table tag tags target targeted template templates temporary text thread thumb thumbnail
tier time timelock timeout timer timestamp timestamps title to token tokens topic total
transfer translated transports trigger trust trusted ts ttl type typing unavailable unique
unix unknown unlink unread update updated updates upload uploaded uptime url urls usage used
user username users utf8 uuid v valid value values vcard vcards verification verified verify
version video view viewed views visible voice vote voter voters votes voting wa wait
waveform web webhooks webjs webp weight whatsapp when width with worker x y
";

static KNOWN_WORDS: LazyLock<HashSet<&str>> = LazyLock::new(|| WORDS.split_whitespace().collect());

/// Which keys of one object are field names.
pub(super) struct FieldNames {
    /// If its known fields vouch for unknown ones: whether those have to start
    /// with a capital.
    unknown: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Known,
    Unknown,
    NotAFieldName,
}

impl FieldNames {
    /// The field names of an object with these keys.
    pub(super) fn of<'a>(keys: impl Iterator<Item = &'a String>) -> Self {
        let (mut known, mut capitals, mut others) = (0, 0, 0);
        for key in keys.filter(|key| !is_index(key)) {
            match kind(key) {
                Kind::Known => {
                    known += 1;
                    capitals += usize::from(starts_with_capital(key));
                }
                Kind::Unknown | Kind::NotAFieldName => others += 1,
            }
        }
        Self {
            unknown: (known >= MIN_KNOWN && known > others).then_some(capitals * 2 > known),
        }
    }

    /// Where nothing vouches for unknown names: only known ones stay.
    pub(super) fn known_only() -> Self {
        Self { unknown: None }
    }

    /// Whether `key`, one of the object's keys, is a field name or an index.
    pub(super) fn contains(&self, key: &str) -> bool {
        is_index(key)
            || match kind(key) {
                Kind::Known => true,
                Kind::Unknown => self.unknown == Some(starts_with_capital(key)),
                Kind::NotAFieldName => false,
            }
    }
}

/// `0` to `999`: an item's place in a list written as an object.
fn is_index(key: &str) -> bool {
    key.len() <= 3 && is_digits(key)
}

/// Whether the first letter of `key`, behind any `_`, is a capital.
fn starts_with_capital(key: &str) -> bool {
    key.trim_start_matches('_')
        .starts_with(|c: char| c.is_ascii_uppercase())
}

fn kind(key: &str) -> Kind {
    if key.len() > MAX_LEN || count_digits(key) > MAX_DIGITS {
        return Kind::NotAFieldName;
    }
    let Some(words) = words(key) else {
        return Kind::NotAFieldName;
    };
    if words.iter().all(|word| is_known(word)) {
        Kind::Known
    } else if words.iter().all(|word| is_known(word) || is_wordlike(word)) {
        Kind::Unknown
    } else {
        Kind::NotAFieldName
    }
}

/// The words of a key in `camelCase`, `PascalCase`, `snake_case` or
/// `SCREAMING_CASE`, each with the digits behind it (`Sha256`), or `None` if it
/// has another form. Up to two `_` may stand in front (`_data`, `__x_id`).
fn words(key: &str) -> Option<Vec<&str>> {
    let name = key
        .strip_prefix("__")
        .or_else(|| key.strip_prefix('_'))
        .unwrap_or(key);
    let mut words = Vec::new();
    for part in name.split('_') {
        let mut rest = part;
        // An empty part is a `_` too many.
        loop {
            let (word, tail) = rest.split_at(word_len(rest)?);
            words.push(word);
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
    }
    Some(words)
}

/// How long the word at the start of `text` is, or `None` if there is none.
fn word_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let run = |from: usize, is: fn(&u8) -> bool| bytes[from..].iter().take_while(|b| is(b)).count();
    let upper = run(0, u8::is_ascii_uppercase);
    let lower = run(upper, u8::is_ascii_lowercase);
    let letters = match (upper, lower) {
        (0, 0) => return None,
        (0 | 1, _) | (_, 0) => upper + lower,
        // `JIDs`: the plural of an acronym.
        (_, 1) if bytes[upper] == b's' => upper + 1,
        // `URLHash`: the last capital starts the next word.
        _ => upper - 1,
    };
    let len = letters + run(letters, u8::is_ascii_digit);
    // `a1b2`: digits inside a word are a code, not a name.
    let goes_on = len > letters && bytes.get(len).is_some_and(u8::is_ascii_lowercase);
    (!goes_on).then_some(len)
}

fn is_known(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    KNOWN_WORDS.contains(word.as_str())
        || KNOWN_WORDS.contains(word.trim_end_matches(|c: char| c.is_ascii_digit()))
}

/// Whether an unknown word could be one at all. Encoded data splits into
/// pieces that are too short, have digits or can't be pronounced.
fn is_wordlike(word: &str) -> bool {
    let is_vowel = |b: &u8| b"aeiouy".contains(&b.to_ascii_lowercase());
    WORD_LEN.contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_alphabetic())
        && word.as_bytes().iter().any(is_vowel)
        && word
            .as_bytes()
            .split(is_vowel)
            .all(|consonants| consonants.len() <= MAX_CONSONANTS)
}
