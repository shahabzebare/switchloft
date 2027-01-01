//! Identifiers: servers, sessions, chats and messages.
//!
//! Wire formats come from research: `receiving-chats-events.md` §6,
//! `sending-messages.md` §2.3 and `contacts-groups-labels-profile.md` §2.
//!
//! **Privacy:** chat and message ids contain phone numbers. Never log their
//! `Debug` or `Display` output at `info` or above. [`IdError`] messages never
//! repeat the input for the same reason.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use ulid::Ulid;

/// Why an id failed to parse. The message never repeats the input, because ids
/// contain phone numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// The server id is not a ULID.
    #[error("server id is not a ULID")]
    InvalidServerId,
    /// The temp id of an optimistic send is not a ULID.
    #[error("temp id is not a ULID")]
    InvalidTempId,
    /// The chat id has no `@`.
    #[error("chat id has no '@'")]
    MissingAt,
    /// The chat id has more than one `@`.
    #[error("chat id has more than one '@'")]
    MultipleAt,
    /// The chat id has nothing before the `@`.
    #[error("chat id has an empty user part")]
    EmptyUser,
    /// The part before the `@` holds `_`, whitespace or a control character.
    #[error("chat id user part has a character chat ids never contain")]
    InvalidUser,
    /// The suffix after the `@` is not one WAHA uses.
    #[error("chat id has an unknown suffix")]
    UnknownSuffix,
    /// The message id doesn't start with `true_` or `false_`.
    #[error("message id doesn't start with true_ or false_")]
    InvalidFromMe,
    /// The message id has no `_{msgId}` after its chat id.
    #[error("message id has no message part after the chat id")]
    MissingMessagePart,
    /// The message part is empty or holds `@`, whitespace or a control character.
    #[error("message id has an invalid message part")]
    InvalidMessagePart,
}

/// A WAHA server the user added. It is a local ULID that is never sent to WAHA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServerId(Ulid);

impl ServerId {
    /// A new random id.
    #[expect(
        clippy::new_without_default,
        reason = "a random id is not a sensible Default: derived Defaults would mint ids"
    )]
    pub fn new() -> Self {
        Self(Ulid::generate())
    }
}

impl fmt::Display for ServerId {
    /// The 26-character uppercase ULID.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for ServerId {
    type Err = IdError;

    /// Parses a ULID in either case.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(s)
            .map(Self)
            .map_err(|_| IdError::InvalidServerId)
    }
}

/// An optimistic send's own id (spec M4-01, R1): a local ULID that names the
/// message until WAHA confirms it, and after. It is never sent to WAHA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TempId(Ulid);

impl TempId {
    /// A new random id.
    #[expect(
        clippy::new_without_default,
        reason = "a random id is not a sensible Default: derived Defaults would mint ids"
    )]
    pub fn new() -> Self {
        Self(Ulid::generate())
    }
}

impl fmt::Display for TempId {
    /// The 26-character uppercase ULID.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for TempId {
    type Err = IdError;

    /// Parses a ULID in either case.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(s)
            .map(Self)
            .map_err(|_| IdError::InvalidTempId)
    }
}

/// A WAHA session on one server. Session names are unique per server.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionKey {
    /// The server the session runs on.
    pub server: ServerId,
    /// The session name, as WAHA reports it.
    pub name: String,
}

/// The part of a chat id before the `@`: a phone number, a LID, or a group,
/// channel or broadcast-list number.
///
/// Only [`ChatId::parse`] builds one, so it is never empty and never holds
/// `@`, `_`, whitespace or control characters. `_` is excluded because it
/// separates the parts of a [`MessageId`]. A caller can still move one into
/// another variant; [`ChatId`] compares by text, so that never makes two
/// different ids for one chat.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserPart(String);

impl UserPart {
    /// The text before the `@`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parse(user: &str) -> Result<Self, IdError> {
        if user.is_empty() {
            return Err(IdError::EmptyUser);
        }
        if user
            .chars()
            .any(|c| c == '_' || c.is_whitespace() || c.is_control())
        {
            return Err(IdError::InvalidUser);
        }
        Ok(Self(user.to_owned()))
    }
}

/// The user part of `status@broadcast`.
const STATUS_USER: &str = "status";

/// A WhatsApp chat id, typed by its suffix (research receiving §6).
///
/// `@s.whatsapp.net` ids, which appear in engine `_data`, are stored as
/// `@c.us`, so the app never sends the `@s.whatsapp.net` form. The user part
/// is kept as it came: a device suffix such as `123:12` is not stripped.
///
/// Equality, hashing and order use the canonical text parts (the user part,
/// then the suffix), not the variant, so they agree with `Display`: a
/// `Broadcast` built from the user part `status` is `status@broadcast`, and
/// it equals [`ChatId::Status`].
#[derive(Debug, Clone)]
pub enum ChatId {
    /// A user by phone number: `<number>@c.us`, also parsed from `@s.whatsapp.net`.
    Contact(UserPart),
    /// A user by hidden "linked" id: `<lid>@lid`.
    Lid(UserPart),
    /// A group: `<id>@g.us`.
    Group(UserPart),
    /// A channel: `<id>@newsletter`.
    Newsletter(UserPart),
    /// Status updates: `status@broadcast`.
    Status,
    /// A broadcast list: any other `<id>@broadcast`.
    Broadcast(UserPart),
}

impl ChatId {
    /// Parses a chat id.
    ///
    /// Suffixes match exactly and case-sensitively: `c.us`, `s.whatsapp.net`
    /// (stored as `c.us`), `lid`, `g.us`, `newsletter` and `broadcast`.
    ///
    /// **Device suffixes:** a JID with a device number, such as
    /// `123:12@s.whatsapp.net` (`me.jid`, or ids inside engine `_data`),
    /// parses to `Contact("123:12")`, which displays as `123:12@c.us`. That
    /// is not a chat: WAHA never sends it, and it must not be used for
    /// requests or as a chat key. Whether to strip the suffix is an open
    /// question on #21.
    ///
    /// # Errors
    ///
    /// [`IdError`] when there isn't exactly one `@`, the user part is empty or
    /// holds `_`, whitespace or a control character, or the suffix is unknown.
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let (user, suffix) = s.split_once('@').ok_or(IdError::MissingAt)?;
        if suffix.contains('@') {
            return Err(IdError::MultipleAt);
        }
        let variant: fn(UserPart) -> ChatId = match suffix {
            "c.us" | "s.whatsapp.net" => ChatId::Contact,
            "lid" => ChatId::Lid,
            "g.us" => ChatId::Group,
            "newsletter" => ChatId::Newsletter,
            "broadcast" if user == STATUS_USER => return Ok(ChatId::Status),
            "broadcast" => ChatId::Broadcast,
            _ => return Err(IdError::UnknownSuffix),
        };
        UserPart::parse(user).map(variant)
    }

    /// The canonical form of this id. Parsing already turns `@s.whatsapp.net`
    /// into `@c.us`, so this is the same id; it is idempotent.
    #[must_use]
    pub fn canonical(&self) -> ChatId {
        self.clone()
    }

    /// The id for a URL path segment: every byte outside `A-Z a-z 0-9 - . _ ~`
    /// is percent-encoded, so `@` becomes `%40` (research receiving §5).
    #[must_use]
    pub fn path_encoded(&self) -> String {
        let (user, suffix) = self.parts();
        let mut out = String::with_capacity(user.len() + suffix.len() + 3);
        percent_encode_into(&mut out, user);
        percent_encode_into(&mut out, "@");
        percent_encode_into(&mut out, suffix);
        out
    }

    /// The user part and the canonical suffix.
    fn parts(&self) -> (&str, &'static str) {
        match self {
            ChatId::Contact(user) => (user.as_str(), "c.us"),
            ChatId::Lid(user) => (user.as_str(), "lid"),
            ChatId::Group(user) => (user.as_str(), "g.us"),
            ChatId::Newsletter(user) => (user.as_str(), "newsletter"),
            ChatId::Status => (STATUS_USER, "broadcast"),
            ChatId::Broadcast(user) => (user.as_str(), "broadcast"),
        }
    }
}

impl PartialEq for ChatId {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for ChatId {}

impl Hash for ChatId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

impl PartialOrd for ChatId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ChatId {
    /// By user part, then suffix.
    fn cmp(&self, other: &Self) -> Ordering {
        self.parts().cmp(&other.parts())
    }
}

impl fmt::Display for ChatId {
    /// The wire form, for example `123@c.us`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (user, suffix) = self.parts();
        write!(f, "{user}@{suffix}")
    }
}

impl FromStr for ChatId {
    type Err = IdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Appends `text` with every byte outside the RFC 3986 unreserved set
/// (`A-Z a-z 0-9 - . _ ~`) written as `%XX`.
fn percent_encode_into(out: &mut String, text: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0F)]));
        }
    }
}

/// A full ("serialized") message id: `{fromMe}_{chatId}_{msgId}[_{participant}]`
/// (research sending §2.3, receiving §6).
///
/// It keeps the exact input, so `Display` returns what WAHA sent. A trailing
/// `_` segment is the participant only if it contains `@`; otherwise it is part
/// of the message id, so a channel id such as `false_1@newsletter_100_AAAA`
/// has the bare id `100_AAAA`.
///
/// Equality and hashing use the parsed parts, like [`ChatId`]: the
/// `@s.whatsapp.net` and `@c.us` forms of one id are equal, even though each
/// displays as it came.
///
/// **Which text to use:** [`MessageId::canonical_string`] agrees with `==`
/// and `Hash`, so use it for persistence and dedupe keys.
/// [`MessageId::as_str`] and `Display` only echo what WAHA sent, for showing
/// it or sending it back as is.
#[derive(Debug, Clone)]
pub struct MessageId {
    raw: String,
    from_me: bool,
    chat: ChatId,
    bare: String,
    participant: Option<ChatId>,
}

impl MessageId {
    /// Parses a full message id.
    ///
    /// # Errors
    ///
    /// [`IdError`] when the id doesn't start with `true_` or `false_`, the chat
    /// id or participant doesn't parse, or the message part is missing, empty
    /// or holds `@`, whitespace or a control character.
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let (from_me, rest) = if let Some(rest) = s.strip_prefix("true_") {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix("false_") {
            (false, rest)
        } else {
            return Err(IdError::InvalidFromMe);
        };

        // Chat user parts never hold `_`, so the chat's `@` comes before the
        // first `_` (a later `@` belongs to the participant), and the chat id
        // ends at the first `_` after that `@`.
        let user_end = rest.find('_').unwrap_or(rest.len());
        let at = rest[..user_end].find('@').ok_or(IdError::MissingAt)?;
        let chat_end = rest[at..]
            .find('_')
            .map(|offset| at + offset)
            .ok_or(IdError::MissingMessagePart)?;
        let chat = ChatId::parse(&rest[..chat_end])?;
        let tail = &rest[chat_end + 1..];

        let (bare, participant) = match tail.rsplit_once('_') {
            Some((bare, last)) if last.contains('@') => (bare, Some(ChatId::parse(last)?)),
            _ => (tail, None),
        };
        if bare.is_empty()
            || bare
                .chars()
                .any(|c| c == '@' || c.is_whitespace() || c.is_control())
        {
            return Err(IdError::InvalidMessagePart);
        }

        Ok(Self {
            raw: s.to_owned(),
            from_me,
            chat,
            bare: bare.to_owned(),
            participant,
        })
    }

    /// Whether the message was sent by this session's account.
    pub fn from_me(&self) -> bool {
        self.from_me
    }

    /// The chat the message belongs to.
    pub fn chat(&self) -> &ChatId {
        &self.chat
    }

    /// The bare WhatsApp message id, which edits, revokes and `replyTo.id` use.
    pub fn bare(&self) -> &str {
        &self.bare
    }

    /// The sender in a group or status, when the id carries one.
    pub fn participant(&self) -> Option<&ChatId> {
        self.participant.as_ref()
    }

    /// The id exactly as parsed. Use it to show or echo what WAHA sent; use
    /// [`MessageId::canonical_string`] for keys.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// The canonical text form, built from the parts: an `@s.whatsapp.net`
    /// chat or participant is written as `@c.us`, and nothing is
    /// percent-encoded. `false_123@s.whatsapp.net_AAA` and
    /// `false_123@c.us_AAA` both give `false_123@c.us_AAA`.
    ///
    /// Two ids are `==` exactly when their canonical strings are equal, and
    /// the string parses back to an equal id, so use it for persistence and
    /// dedupe keys.
    #[must_use]
    pub fn canonical_string(&self) -> String {
        self.render(false)
    }

    /// The id for a URL path segment, built from the canonical parts (so an
    /// `@s.whatsapp.net` chat is sent as `@c.us`) and percent-encoded like
    /// [`ChatId::path_encoded`]: `true_123@c.us_AAA` becomes
    /// `true_123%40c.us_AAA`.
    #[must_use]
    pub fn path_encoded(&self) -> String {
        self.render(true)
    }

    /// `{fromMe}_{chat}_{bare}[_{participant}]` from the canonical parts,
    /// with every part percent-encoded when `encode` is set.
    fn render(&self, encode: bool) -> String {
        let push = |out: &mut String, text: &str| {
            if encode {
                percent_encode_into(out, text);
            } else {
                out.push_str(text);
            }
        };
        let push_chat = |out: &mut String, chat: &ChatId| {
            let (user, suffix) = chat.parts();
            push(out, user);
            push(out, "@");
            push(out, suffix);
        };
        let mut out = String::with_capacity(self.raw.len() + 8);
        out.push_str(if self.from_me { "true_" } else { "false_" });
        push_chat(&mut out, &self.chat);
        out.push('_');
        push(&mut out, &self.bare);
        if let Some(participant) = &self.participant {
            out.push('_');
            push_chat(&mut out, participant);
        }
        out
    }
}

impl MessageId {
    fn key(&self) -> (bool, &ChatId, &str, Option<&ChatId>) {
        (
            self.from_me,
            &self.chat,
            &self.bare,
            self.participant.as_ref(),
        )
    }
}

impl PartialEq for MessageId {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for MessageId {}

impl Hash for MessageId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl fmt::Display for MessageId {
    /// The exact input.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

impl FromStr for MessageId {
    type Err = IdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

crate::wire_leaf!(ChatId, MessageId);

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn user(s: &str) -> UserPart {
        UserPart(s.to_owned())
    }

    fn chat(s: &str) -> ChatId {
        ChatId::parse(s).unwrap_or_else(|e| panic!("{s} should parse: {e}"))
    }

    fn msg(s: &str) -> MessageId {
        MessageId::parse(s).unwrap_or_else(|e| panic!("{s} should parse: {e}"))
    }

    // ---- ServerId and SessionKey (R1) ------------------------------------

    #[test]
    fn server_id_round_trips_through_display_and_from_str() {
        let id = ServerId::new();
        let text = id.to_string();
        assert_eq!(text.len(), 26, "a ULID is 26 characters: {text}");
        assert_eq!(text, text.to_ascii_uppercase());
        assert_eq!(text.parse::<ServerId>(), Ok(id));
        assert_eq!(text.to_ascii_lowercase().parse::<ServerId>(), Ok(id));
        assert_ne!(ServerId::new(), ServerId::new(), "new() is random");
    }

    #[test]
    fn server_id_rejects_non_ulid_strings() {
        for bad in [
            "",
            "default",
            "01ARZ3NDEKTSV4RRFFQ69G5FA",
            "01ARZ3NDEKTSV4RRFFQ69G5FAVX",
        ] {
            assert_eq!(
                bad.parse::<ServerId>(),
                Err(IdError::InvalidServerId),
                "{bad:?}"
            );
        }
        assert_eq!(
            "01ARZ3NDEKTSV4RRFFQ69G5FAV"
                .parse::<ServerId>()
                .map(|id| id.to_string()),
            Ok("01ARZ3NDEKTSV4RRFFQ69G5FAV".to_owned())
        );
    }

    #[test]
    fn temp_id_round_trips_through_display_and_from_str() {
        let id = TempId::new();
        let text = id.to_string();
        assert_eq!(text.len(), 26, "a ULID is 26 characters: {text}");
        assert_eq!(text.parse::<TempId>(), Ok(id));
        assert_eq!(text.to_ascii_lowercase().parse::<TempId>(), Ok(id));
        assert_ne!(TempId::new(), TempId::new(), "new() is random");
        for bad in ["", "tmp-1", "01ARZ3NDEKTSV4RRFFQ69G5FA"] {
            assert_eq!(
                bad.parse::<TempId>(),
                Err(IdError::InvalidTempId),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn session_keys_with_same_server_and_name_are_equal() {
        let server = ServerId::new();
        let a = SessionKey {
            server,
            name: "default".to_owned(),
        };
        let b = SessionKey {
            server,
            name: "default".to_owned(),
        };
        let other = SessionKey {
            server,
            name: "sales".to_owned(),
        };
        assert_eq!(a, b);
        assert_ne!(a, other);
        let set: std::collections::HashSet<_> = [a, b, other].into_iter().collect();
        assert_eq!(set.len(), 2);
    }

    // ---- ChatId (R2, R3, R4) ---------------------------------------------

    #[test]
    fn chat_id_parses_each_suffix_into_its_variant() {
        let cases = [
            ("123@c.us", ChatId::Contact(user("123"))),
            ("123@lid", ChatId::Lid(user("123"))),
            ("123@g.us", ChatId::Group(user("123"))),
            ("123@newsletter", ChatId::Newsletter(user("123"))),
            ("status@broadcast", ChatId::Status),
            ("123@broadcast", ChatId::Broadcast(user("123"))),
        ];
        for (input, expected) in cases {
            assert_eq!(ChatId::parse(input), Ok(expected.clone()), "{input}");
            assert_eq!(expected.to_string(), input);
            assert_eq!(input.parse::<ChatId>(), Ok(expected));
        }
    }

    #[test]
    fn chat_id_stores_s_whatsapp_net_as_c_us() {
        let id = chat("123123123@s.whatsapp.net");
        assert_eq!(id, ChatId::Contact(user("123123123")));
        assert_eq!(id, chat("123123123@c.us"));
        assert_eq!(id.to_string(), "123123123@c.us");
    }

    #[test]
    fn chat_id_canonical_turns_s_whatsapp_net_into_c_us() {
        assert_eq!(chat("1@s.whatsapp.net").canonical().to_string(), "1@c.us");
        assert_eq!(chat("1@lid").canonical().to_string(), "1@lid");
        let group = chat("120363000000000001@g.us");
        assert_eq!(group.canonical(), group);
        assert_eq!(group.canonical().canonical(), group.canonical());
    }

    /// Review finding: `UserPart` is public and `Clone`, so code outside the
    /// crate can build `Broadcast("status")`. It displays as
    /// `status@broadcast`, so it is the same chat as `Status`: equal, with
    /// the same hash and order, and its text parses back to an equal id.
    #[test]
    fn chat_id_equality_uses_the_canonical_parts() {
        use std::cmp::Ordering;
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let hash = |id: &ChatId| {
            let mut hasher = DefaultHasher::new();
            id.hash(&mut hasher);
            hasher.finish()
        };
        let built = ChatId::Broadcast(user(STATUS_USER));
        assert_eq!(built.to_string(), "status@broadcast");
        assert_eq!(built, ChatId::Status);
        assert_eq!(hash(&built), hash(&ChatId::Status));
        assert_eq!(built.cmp(&ChatId::Status), Ordering::Equal);
        assert_eq!(built.partial_cmp(&ChatId::Status), Some(Ordering::Equal));
        assert_eq!(ChatId::parse(&built.to_string()), Ok(built.clone()));
        // Different chats stay different.
        assert_ne!(ChatId::Broadcast(user("123")), ChatId::Status);
        assert_ne!(
            ChatId::Broadcast(user("123")).cmp(&ChatId::Status),
            Ordering::Equal
        );
        assert_ne!(chat("123@c.us"), chat("123@lid"));
        assert_ne!(chat("123@g.us"), chat("124@g.us"));
    }

    /// Open question on #21: should `canonical()` strip a device suffix? Until
    /// the owner decides, the user part is kept verbatim.
    #[test]
    fn chat_id_keeps_jid_device_suffix_verbatim() {
        let jid = chat("123:12@s.whatsapp.net");
        assert_eq!(jid, ChatId::Contact(user("123:12")));
        assert_eq!(jid.to_string(), "123:12@c.us");
        assert_eq!(jid.canonical(), jid);
    }

    #[test]
    fn chat_id_rejects_unknown_suffixes_and_malformed_ids() {
        let cases = [
            ("", IdError::MissingAt),
            ("123", IdError::MissingAt),
            ("123@foo", IdError::UnknownSuffix),
            ("123@C.US", IdError::UnknownSuffix),
            ("123@c.us ", IdError::UnknownSuffix),
            ("123@", IdError::UnknownSuffix),
            // The docs' typo (research channels §3.6).
            ("11111111111@newsltter", IdError::UnknownSuffix),
            ("@c.us", IdError::EmptyUser),
            ("1@2@c.us", IdError::MultipleAt),
            ("12_3@c.us", IdError::InvalidUser),
            ("12 3@c.us", IdError::InvalidUser),
            (" 123@c.us", IdError::InvalidUser),
            ("12\n3@c.us", IdError::InvalidUser),
            ("12\u{0}3@lid", IdError::InvalidUser),
        ];
        for (input, expected) in cases {
            assert_eq!(ChatId::parse(input), Err(expected), "{input:?}");
        }
    }

    #[test]
    fn id_errors_never_echo_the_input() {
        let errors = [
            "4915112345678".parse::<ServerId>().err(),
            ChatId::parse("4915112345678@foo").err(),
            ChatId::parse("4915112345678").err(),
            ChatId::parse("49151_12345678@c.us").err(),
            MessageId::parse("maybe_4915112345678@c.us_AAA").err(),
            MessageId::parse("true_4915112345678@c.us").err(),
            MessageId::parse("true_4915112345678@c.us_A@A").err(),
        ];
        for error in errors {
            let error = error.expect("every input above is invalid");
            let text = error.to_string();
            assert!(!text.contains("4915112345678"), "{text}");
            assert!(!text.contains("12345678"), "{text}");
        }
    }

    #[test]
    fn chat_id_path_encoded_writes_at_as_percent_40() {
        assert_eq!(chat("123@g.us").path_encoded(), "123%40g.us");
        assert_eq!(chat("123@lid").path_encoded(), "123%40lid");
        assert_eq!(chat("123@c.us").path_encoded(), "123%40c.us");
        assert_eq!(chat("123@s.whatsapp.net").path_encoded(), "123%40c.us");
        assert_eq!(
            chat("status@broadcast").path_encoded(),
            "status%40broadcast"
        );
        assert_eq!(chat("1-2@g.us").path_encoded(), "1-2%40g.us");
        // Anything else that isn't URL-safe is encoded too.
        assert_eq!(
            chat("1/2?3#4%@c.us").path_encoded(),
            "1%2F2%3F3%234%25%40c.us"
        );
        assert_eq!(chat("123:12@c.us").path_encoded(), "123%3A12%40c.us");
    }

    /// AC2: every concrete chat id in `docs/research/*.md`.
    ///
    /// Left out, because they are placeholders and not ids: `phone@c.us` and
    /// `{number}@lid` (sending §2.2), `<intl number>@c.us` (receiving §6),
    /// `55xxxxxxxxxxx@c.us` (channels §3.7). Ids truncated with `…` (`…@c.us`,
    /// `…@lid`, `…@g.us`, `…@newsletter`) are written out in full.
    #[test]
    fn research_example_chat_ids_parse() {
        use ChatId::{Broadcast, Contact, Group, Lid, Newsletter, Status};
        let cases: &[(&str, ChatId, &str)] = &[
            // receiving-chats-events.md
            (
                "71111111111@c.us",
                Contact(user("71111111111")),
                "71111111111@c.us",
            ), // §2
            ("123@lid", Lid(user("123")), "123@lid"), // §2
            (
                "123:12@s.whatsapp.net",
                Contact(user("123:12")),
                "123:12@c.us",
            ), // §2 jid
            (
                "11111111111@c.us",
                Contact(user("11111111111")),
                "11111111111@c.us",
            ), // §4.2
            ("79111111@c.us", Contact(user("79111111")), "79111111@c.us"), // §4.4
            (
                "123123123@c.us",
                Contact(user("123123123")),
                "123123123@c.us",
            ), // §4.7
            (
                "111111111111111111@g.us",
                Group(user("111111111111111111")),
                "111111111111111111@g.us",
            ), // §4.8
            (
                "22222222222@c.us",
                Contact(user("22222222222")),
                "22222222222@c.us",
            ), // §4.9
            ("123@c.us", Contact(user("123")), "123@c.us"), // §5
            ("status@broadcast", Status, "status@broadcast"), // §6
            ("1111@c.us", Contact(user("1111")), "1111@c.us"), // §4.2 "…@c.us"
            ("1111@lid", Lid(user("1111")), "1111@lid"), // §6 "…@lid"
            // sessions-auth-dashboard.md
            (
                "11111111111@c.us",
                Contact(user("11111111111")),
                "11111111111@c.us",
            ), // §4.1
            ("123123@lid", Lid(user("123123")), "123123@lid"), // §4.1
            (
                "123123:123@s.whatsapp.net",
                Contact(user("123123:123")),
                "123123:123@c.us",
            ), // §4.1 jid
            // contacts-groups-labels-profile.md
            ("123@g.us", Group(user("123")), "123@g.us"), // §2
            (
                "123:45@s.whatsapp.net",
                Contact(user("123:45")),
                "123:45@c.us",
            ), // §2 jid
            ("1111@g.us", Group(user("1111")), "1111@g.us"), // §3.4 "…@g.us"
            (
                "11231231231@c.us",
                Contact(user("11231231231")),
                "11231231231@c.us",
            ), // §4.1
            (
                "23423462304912@lid",
                Lid(user("23423462304912")),
                "23423462304912@lid",
            ), // §4.2
            ("456@c.us", Contact(user("456")), "456@c.us"), // §4.3
            ("111@c.us", Contact(user("111")), "111@c.us"), // §4.4
            // sending-messages.md
            (
                "12132132130@c.us",
                Contact(user("12132132130")),
                "12132132130@c.us",
            ), // §2.1
            (
                "12132132131@c.us",
                Contact(user("12132132131")),
                "12132132131@c.us",
            ), // §2.2
            ("123123123@lid", Lid(user("123123123")), "123123123@lid"), // §2.2
            (
                "12312312123133@g.us",
                Group(user("12312312123133")),
                "12312312123133@g.us",
            ), // §2.2
            (
                "12312312123133@newsletter",
                Newsletter(user("12312312123133")),
                "12312312123133@newsletter",
            ), // §2.2
            (
                "123123123@s.whatsapp.net",
                Contact(user("123123123")),
                "123123123@c.us",
            ), // §2.2
            (
                "2132132130@c.us",
                Contact(user("2132132130")),
                "2132132130@c.us",
            ), // §5.1
            ("123123@c.us", Contact(user("123123")), "123123@c.us"),    // §5.6
            ("111@g.us", Group(user("111")), "111@g.us"),               // §5.10
            ("333@c.us", Contact(user("333")), "333@c.us"),             // §5.10
            // channels-status.md
            (
                "123123123@newsletter",
                Newsletter(user("123123123")),
                "123123123@newsletter",
            ), // §1
            ("123@newsletter", Newsletter(user("123")), "123@newsletter"), // §2.1
            (
                "111111111111111111@newsletter",
                Newsletter(user("111111111111111111")),
                "111111111111111111@newsletter",
            ), // §3.1
            (
                "11111111111@newsletter",
                Newsletter(user("11111111111")),
                "11111111111@newsletter",
            ), // §3.6
            (
                "1111@newsletter",
                Newsletter(user("1111")),
                "1111@newsletter",
            ), // §3.3 "…@newsletter"
            // Broadcast lists: research names `*@broadcast` (sessions §4.2) without an example.
            (
                "1234567890@broadcast",
                Broadcast(user("1234567890")),
                "1234567890@broadcast",
            ),
        ];
        for (input, expected, canonical) in cases {
            let id = chat(input);
            assert_eq!(&id, expected, "{input}");
            assert_eq!(id.canonical().to_string(), *canonical, "{input}");
            assert!(!id.path_encoded().contains('@'), "{input}");
        }
    }

    fn arb_user() -> impl Strategy<Value = String> {
        prop_oneof![
            "[0-9]{1,20}",
            "[0-9]{1,15}:[0-9]{1,3}",
            "[A-Za-z0-9.:+=~-]{1,20}",
            "[^@_\\s\\p{C}]{1,12}",
        ]
    }

    fn arb_chat_text() -> impl Strategy<Value = String> {
        let suffix = prop_oneof![
            Just("c.us"),
            Just("s.whatsapp.net"),
            Just("lid"),
            Just("g.us"),
            Just("newsletter"),
            Just("broadcast"),
        ];
        prop_oneof![
            (arb_user(), suffix).prop_map(|(u, s)| format!("{u}@{s}")),
            Just("status@broadcast".to_owned()),
        ]
    }

    /// A chat id built straight from a variant, as code outside the crate
    /// can, with `status` as a likely user part.
    fn arb_built_chat() -> impl Strategy<Value = ChatId> {
        let user = prop_oneof![Just(STATUS_USER.to_owned()), "[0-9]{1,2}"].prop_map(UserPart);
        (0..7_u8, user).prop_map(|(variant, user)| match variant {
            0 => ChatId::Contact(user),
            1 => ChatId::Lid(user),
            2 => ChatId::Group(user),
            3 => ChatId::Newsletter(user),
            4 => ChatId::Status,
            _ => ChatId::Broadcast(user),
        })
    }

    proptest! {
        #[test]
        fn prop_server_id_round_trips(time in 0u64..(1 << 48), random in any::<u128>()) {
            let id = ServerId(Ulid::from_parts(time, random));
            prop_assert_eq!(id.to_string().parse::<ServerId>(), Ok(id));
            prop_assert_eq!(id.to_string().to_ascii_lowercase().parse::<ServerId>(), Ok(id));
        }

        #[test]
        fn prop_chat_id_round_trips_and_canonical_is_idempotent(text in arb_chat_text()) {
            let id = ChatId::parse(&text);
            prop_assert!(id.is_ok(), "{text:?} should parse: {id:?}");
            let id = id.unwrap_or(ChatId::Status);
            prop_assert_eq!(ChatId::parse(&id.to_string()), Ok(id.clone()));
            prop_assert_eq!(id.canonical().canonical(), id.canonical());
            prop_assert!(!id.path_encoded().contains('@'));
            if let Some(user) = text.strip_suffix("@s.whatsapp.net") {
                prop_assert_eq!(id.to_string(), format!("{user}@c.us"));
                prop_assert_eq!(ChatId::parse(&format!("{user}@c.us")), Ok(id));
            } else {
                prop_assert_eq!(id.to_string(), text);
            }
        }

        /// Any id a caller can build from the variants, including
        /// `Broadcast("status")`: `==`, `Hash` and `Ord` agree with the text,
        /// and the text parses back to an equal id.
        #[test]
        fn prop_chat_id_equality_hash_and_order_follow_the_text(
            a in arb_built_chat(),
            b in arb_built_chat(),
        ) {
            use std::cmp::Ordering;
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let hash = |id: &ChatId| {
                let mut hasher = DefaultHasher::new();
                id.hash(&mut hasher);
                hasher.finish()
            };
            prop_assert_eq!(ChatId::parse(&a.to_string()), Ok(a.clone()));
            let same_text = a.to_string() == b.to_string();
            prop_assert_eq!(a == b, same_text, "{} vs {}", a, b);
            prop_assert_eq!(a.cmp(&b) == Ordering::Equal, same_text, "{} vs {}", a, b);
            if same_text {
                prop_assert_eq!(hash(&a), hash(&b), "{} vs {}", a, b);
            }
        }

        #[test]
        fn prop_chat_id_parse_is_total(text in "\\PC{0,24}|.{0,24}|[0-9a-z._:@ -]{0,24}") {
            if let Ok(id) = ChatId::parse(&text) {
                prop_assert_eq!(ChatId::parse(&id.to_string()), Ok(id.clone()));
                prop_assert!(!id.path_encoded().contains('@'));
            }
        }
    }

    // ---- MessageId (R4, R5) ----------------------------------------------

    #[test]
    fn message_id_exposes_from_me_chat_bare_and_participant() {
        let id = msg("true_120363000000000001@g.us_AAAAAAAAAAAAAAAAAA11_100000000000099@lid");
        assert!(id.from_me());
        assert_eq!(id.chat(), &chat("120363000000000001@g.us"));
        assert_eq!(id.bare(), "AAAAAAAAAAAAAAAAAA11");
        assert_eq!(id.participant(), Some(&chat("100000000000099@lid")));

        let direct = msg("false_22222222222@c.us_AAAAAAAAAAAAAAAAAAA1");
        assert!(!direct.from_me());
        assert_eq!(direct.chat(), &chat("22222222222@c.us"));
        assert_eq!(direct.bare(), "AAAAAAAAAAAAAAAAAAA1");
        assert_eq!(direct.participant(), None);
    }

    #[test]
    fn message_id_trailing_segment_is_participant_only_with_at() {
        // (input, chat, bare, participant)
        let cases: &[(&str, &str, &str, Option<&str>)] = &[
            ("false_1@g.us_AAAA_99@lid", "1@g.us", "AAAA", Some("99@lid")),
            (
                "false_status@broadcast_AAAA_123123@c.us",
                "status@broadcast",
                "AAAA",
                Some("123123@c.us"),
            ),
            (
                "false_1@newsletter_100_AAAA",
                "1@newsletter",
                "100_AAAA",
                None,
            ),
            (
                "false_111@c.us_AAAA_333@c.us",
                "111@c.us",
                "AAAA",
                Some("333@c.us"),
            ),
            ("true_1@c.us_A_B_C", "1@c.us", "A_B_C", None),
            (
                "true_1@g.us_A_B_2@s.whatsapp.net",
                "1@g.us",
                "A_B",
                Some("2@c.us"),
            ),
        ];
        for (input, chat_id, bare, participant) in cases {
            let id = msg(input);
            assert_eq!(id.chat(), &chat(chat_id), "{input}");
            assert_eq!(id.bare(), *bare, "{input}");
            assert_eq!(id.participant(), participant.map(chat).as_ref(), "{input}");
        }
    }

    #[test]
    fn message_id_formats_to_the_exact_input() {
        for input in [
            "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA",
            "true_1@g.us_AAAA_99@lid",
            "false_1@newsletter_100_AAAA",
            "false_123@s.whatsapp.net_AAAA",
        ] {
            let id = msg(input);
            assert_eq!(id.to_string(), input);
            assert_eq!(id.as_str(), input);
            assert_eq!(input.parse::<MessageId>(), Ok(id));
        }
        let jid = msg("false_123@s.whatsapp.net_AAAA");
        assert_eq!(jid.chat().to_string(), "123@c.us");
        assert_ne!(
            jid.to_string(),
            "false_123@c.us_AAAA",
            "Display keeps the exact input"
        );
    }

    /// Review finding: the `@s.whatsapp.net` and `@c.us` forms of one message
    /// are the same id, as they are for `ChatId`.
    #[test]
    fn message_id_equality_uses_the_canonical_parts() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let hash = |id: &MessageId| {
            let mut hasher = DefaultHasher::new();
            id.hash(&mut hasher);
            hasher.finish()
        };
        let jid = msg("false_123@s.whatsapp.net_AAAA");
        let cus = msg("false_123@c.us_AAAA");
        assert_eq!(jid, cus);
        assert_eq!(hash(&jid), hash(&cus));
        let group_jid = msg("true_1@g.us_AAAA_2@s.whatsapp.net");
        assert_eq!(group_jid, msg("true_1@g.us_AAAA_2@c.us"));
        assert_ne!(cus, msg("true_123@c.us_AAAA"));
        assert_ne!(cus, msg("false_123@lid_AAAA"));
        assert_ne!(cus, msg("false_123@c.us_AAAB"));
        assert_ne!(group_jid, msg("true_1@g.us_AAAA_2@lid"));
    }

    /// Review finding: equality uses the canonical parts but `as_str()`
    /// keeps the input, so a store keyed by `as_str()` would keep both forms
    /// of one message. `canonical_string()` is the text key that agrees with
    /// `==` and `Hash`.
    #[test]
    fn message_id_canonical_string_agrees_with_equality() {
        let pairs = [
            (
                "false_123@s.whatsapp.net_AAAA",
                "false_123@c.us_AAAA",
                "false_123@c.us_AAAA",
            ),
            (
                "true_1@g.us_AAAA_2@s.whatsapp.net",
                "true_1@g.us_AAAA_2@c.us",
                "true_1@g.us_AAAA_2@c.us",
            ),
            (
                "false_1@newsletter_100_AAAA",
                "false_1@newsletter_100_AAAA",
                "false_1@newsletter_100_AAAA",
            ),
        ];
        for (a, b, canonical) in pairs {
            let (a, b) = (msg(a), msg(b));
            assert_eq!(a, b);
            assert_eq!(a.canonical_string(), canonical);
            assert_eq!(b.canonical_string(), canonical);
            assert_eq!(msg(canonical), a, "the canonical string parses back");
        }
        // Different ids keep different canonical strings.
        assert_ne!(
            msg("false_123@c.us_AAAA").canonical_string(),
            msg("false_123@lid_AAAA").canonical_string()
        );
        // Unlike `path_encoded()`, nothing is percent-encoded.
        assert_eq!(
            msg("true_123:12@c.us_A~B").canonical_string(),
            "true_123:12@c.us_A~B"
        );
    }

    #[test]
    fn message_id_rejects_malformed_ids() {
        let cases = [
            ("", IdError::InvalidFromMe),
            ("AAAA", IdError::InvalidFromMe),
            ("maybe_1@c.us_AAAA", IdError::InvalidFromMe),
            ("TRUE_1@c.us_AAAA", IdError::InvalidFromMe),
            ("true1@c.us_AAAA", IdError::InvalidFromMe),
            ("true_1@c.us", IdError::MissingMessagePart),
            ("true_1@c.us_", IdError::InvalidMessagePart),
            ("true_1@c.us__2@lid", IdError::InvalidMessagePart),
            ("true_1@c.us_A A", IdError::InvalidMessagePart),
            ("true_1@g.us_AAAA_2@foo", IdError::UnknownSuffix),
            ("true_1@g.us_AAAA_@lid", IdError::EmptyUser),
            ("true_1@g.us_A@B_2@lid", IdError::InvalidMessagePart),
            ("true_1@g.us_2@lid", IdError::InvalidMessagePart),
            ("true_1c.us_AAAA", IdError::MissingAt),
            // Review finding: the chat's `@` comes before the first `_`, so a
            // participant's `@` doesn't count.
            ("true_1c.us_AAAA_2@lid", IdError::MissingAt),
            ("true_1c.us_AAAA_2@lid_X", IdError::MissingAt),
            ("true_", IdError::MissingAt),
            ("true_1@foo_AAAA", IdError::UnknownSuffix),
            ("true_@c.us_AAAA", IdError::EmptyUser),
        ];
        for (input, expected) in cases {
            assert_eq!(MessageId::parse(input), Err(expected), "{input:?}");
        }
    }

    #[test]
    fn message_id_path_encoded_matches_research_example() {
        // receiving §5 and sending §2.3: `PUT …/chats/123%40c.us/messages/true_123%40c.us_AAA`.
        assert_eq!(
            msg("true_123@c.us_AAA").path_encoded(),
            "true_123%40c.us_AAA"
        );
        // sending §5.9: `DELETE …/chats/111%40c.us/messages/true_111%40c.us_AAA`.
        assert_eq!(
            msg("true_111@c.us_AAA").path_encoded(),
            "true_111%40c.us_AAA"
        );
        assert_eq!(
            msg("true_111@g.us_4CC5AAAA_9999@lid").path_encoded(),
            "true_111%40g.us_4CC5AAAA_9999%40lid"
        );
    }

    #[test]
    fn message_id_path_encoded_uses_the_canonical_chat() {
        // receiving §6: convert `@s.whatsapp.net` to `@c.us` and never send it.
        assert_eq!(
            msg("false_1@s.whatsapp.net_AAA").path_encoded(),
            "false_1%40c.us_AAA"
        );
        assert_eq!(
            msg("false_1@g.us_AAA_2@s.whatsapp.net").path_encoded(),
            "false_1%40g.us_AAA_2%40c.us"
        );
    }

    /// AC2: every concrete message id in `docs/research/*.md`. Ids truncated
    /// with `…` or `...` are written out in full (the filler is marked).
    /// Placeholders such as `{fromMe}_{id}@newsletter_{serverID}_{clientID}`
    /// (channels §3.6) and `false_...` (sending §2.1, engines §3.2), and the
    /// media file name `false_status@broadcast_…_123123@c.us.jpg`
    /// (channels §3.8), are not ids and are left out.
    #[test]
    fn research_example_message_ids_parse() {
        // (input, from_me, chat, bare, participant)
        let cases: &[(&str, bool, &str, &str, Option<&str>)] = &[
            // receiving-chats-events.md
            (
                "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA",
                false,
                "11111111111@c.us",
                "AAAAAAAAAAAAAAAAAAAA",
                None,
            ), // §4.2
            (
                "true_11111111111@c.us_4CC5FILLER",
                true,
                "11111111111@c.us",
                "4CC5FILLER",
                None,
            ), // §4.3 "4CC5…"
            (
                "true_120363FILLER@g.us_4CC5FILLER_9999@lid",
                true,
                "120363FILLER@g.us",
                "4CC5FILLER",
                Some("9999@lid"),
            ), // §4.3 group form
            (
                "false_79111111@c.us_1111FILLER",
                false,
                "79111111@c.us",
                "1111FILLER",
                None,
            ), // §4.4
            (
                "true_79111111@c.us_1111FILLER",
                true,
                "79111111@c.us",
                "1111FILLER",
                None,
            ), // §4.4 reaction.messageId
            (
                "false_1231243123@c.us_BBBBFILLER",
                false,
                "1231243123@c.us",
                "BBBBFILLER",
                None,
            ), // §4.6
            ("true_123@c.us_AAA", true, "123@c.us", "AAA", None), // §5
            // sending-messages.md
            (
                "true_11111111111@c.us_AAAAFILLER",
                true,
                "11111111111@c.us",
                "AAAAFILLER",
                None,
            ), // §2.3 "AAAA..."
            (
                "false_11111111111@g.us_AAAAAAAAAAAAAAAAAAAA_33333333333@c.us",
                false,
                "11111111111@g.us",
                "AAAAAAAAAAAAAAAAAAAA",
                Some("33333333333@c.us"),
            ), // §2.3
            (
                "false_123@g.us_AAAAAAAAAAAAAAAAAAAA_2132132130@c.us",
                false,
                "123@g.us",
                "AAAAAAAAAAAAAAAAAAAA",
                Some("2132132130@c.us"),
            ), // §5.1
            (
                "true_321321321@c.us_83ACBAAAAAAAAAAAAAAAAAAAA",
                true,
                "321321321@c.us",
                "83ACBAAAAAAAAAAAAAAAAAAAA",
                None,
            ), // §5.5
            ("false_111@c.us_AAAA", false, "111@c.us", "AAAA", None), // §5.8
            ("true_111@c.us_AAA", true, "111@c.us", "AAA", None),     // §5.9
            (
                "false_111@c.us_AAAA_333@c.us",
                false,
                "111@c.us",
                "AAAA",
                Some("333@c.us"),
            ), // §5.10
            (
                "true_111@g.us_4CCFILLER_9999@lid",
                true,
                "111@g.us",
                "4CCFILLER",
                Some("9999@lid"),
            ), // §7 "4CC..."
            // channels-status.md
            (
                "true_111111111111111111@newsletter_1111111111111111111111",
                true,
                "111111111111111111@newsletter",
                "1111111111111111111111",
                None,
            ), // §3.5
            (
                "false_123123@newsletter_111FILLER",
                false,
                "123123@newsletter",
                "111FILLER",
                None,
            ), // §3.5 "111…"
            (
                "false_11111111111@newsletter_100_AAAAAAAAAAAAAAAAAAAA",
                false,
                "11111111111@newsletter",
                "100_AAAAAAAAAAAAAAAAAAAA",
                None,
            ), // §3.6 format 1
            (
                "false_11111111111@newsletter_AAAAAAAAAAAAAAAAAAAA",
                false,
                "11111111111@newsletter",
                "AAAAAAAAAAAAAAAAAAAA",
                None,
            ), // §3.6 format 2
            (
                "false_11111111111@newsletter_123",
                false,
                "11111111111@newsletter",
                "123",
                None,
            ), // §3.6 format 3
            (
                "false_status@broadcast_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA_123123@c.us",
                false,
                "status@broadcast",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                Some("123123@c.us"),
            ), // §3.8
        ];
        for (input, from_me, chat_id, bare, participant) in cases {
            let id = msg(input);
            assert_eq!(id.from_me(), *from_me, "{input}");
            assert_eq!(id.chat(), &chat(chat_id), "{input}");
            assert_eq!(id.bare(), *bare, "{input}");
            assert_eq!(id.participant(), participant.map(chat).as_ref(), "{input}");
            assert_eq!(id.to_string(), *input);
            assert!(!id.path_encoded().contains('@'), "{input}");
        }
    }

    fn arb_bare() -> impl Strategy<Value = String> {
        prop_oneof![
            "[A-F0-9]{16,32}",
            "[0-9]{1,5}_[A-Z0-9]{8,24}",
            "[A-Za-z0-9._:-]{1,24}",
            "[^@\\s\\p{C}]{1,12}",
        ]
        .prop_filter("the last segment must not look like a participant", |b| {
            !b.rsplit('_').next().is_some_and(|last| last.contains('@'))
        })
    }

    fn arb_participant() -> impl Strategy<Value = Option<String>> {
        let user = prop_oneof!["[0-9]{1,18}", "[0-9]{1,12}:[0-9]{1,2}"];
        let suffix = prop_oneof![Just("c.us"), Just("lid"), Just("s.whatsapp.net")];
        proptest::option::of((user, suffix).prop_map(|(u, s)| format!("{u}@{s}")))
    }

    proptest! {
        #[test]
        fn prop_message_id_round_trips(
            from_me in any::<bool>(),
            chat_text in arb_chat_text(),
            bare in arb_bare(),
            participant in arb_participant(),
        ) {
            let mut input = format!("{from_me}_{chat_text}_{bare}");
            if let Some(p) = &participant {
                input.push('_');
                input.push_str(p);
            }
            let id = MessageId::parse(&input);
            prop_assert!(id.is_ok(), "{input:?} should parse: {id:?}");
            let id = id.unwrap_or_else(|_| msg("true_1@c.us_A"));
            prop_assert_eq!(id.to_string(), input.clone());
            prop_assert_eq!(MessageId::parse(&id.to_string()), Ok(id.clone()));
            prop_assert_eq!(id.from_me(), from_me);
            prop_assert_eq!(id.chat(), &chat(&chat_text));
            prop_assert_eq!(id.bare(), bare.as_str());
            let expected_participant = participant.as_deref().map(chat);
            prop_assert_eq!(id.participant(), expected_participant.as_ref());
            prop_assert!(!id.path_encoded().contains('@'));
            // The canonical string parses back to an equal id, is idempotent
            // and never holds `@s.whatsapp.net`.
            let canonical = id.canonical_string();
            let reparsed = MessageId::parse(&canonical);
            prop_assert_eq!(reparsed.as_ref(), Ok(&id));
            prop_assert_eq!(reparsed.map(|r| r.canonical_string()), Ok(canonical.clone()));
            prop_assert!(!canonical.contains("s.whatsapp.net"), "{canonical}");
        }

        #[test]
        fn prop_message_id_parse_is_total(text in "\\PC{0,40}|.{0,40}|(true|false)_[0-9a-z._:@ -]{0,30}") {
            if let Ok(id) = MessageId::parse(&text) {
                prop_assert_eq!(id.to_string(), text.clone());
                prop_assert!(!id.path_encoded().contains('@'));
            }
        }
    }
}
