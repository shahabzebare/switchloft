//! The core's types as DTOs, and what Dart names as the core's ids (spec
//! M1-16, R3 and R5). A conversion takes its source apart field by field, so a
//! new field can't be forgotten.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use switchloft_core::caps::{Action, Capability, Reason};
use switchloft_core::events::{self as core, Server, ServerView, SessionView};
use switchloft_core::inbox::{
    self, ChatCursor, ChatKind, ChatRow, MediaInfo, MediaState, MessageCursor, MessageRef,
    MessageView, Person, Preview, Quoted, ReactionCount,
};
use switchloft_core::media;
use switchloft_core::search;
use switchloft_core::servers::{
    DisconnectReason, KeyProblem, KeyScope, ProbeStep, ServerState, StepState,
};
use switchloft_core::sessions::{HistoryItem, Me, SessionAction, SessionDetail};
use switchloft_core::storage;
use switchloft_core::sync::kinds::MessageKind;
use switchloft_core::unread::UnreadSummary;
use waha_types::{
    Ack, CappingStatus, ChatId, Engine, FailedEvent, FailedReason, MessageCapping, MessageId,
    ReachoutTimelock, ServerId, SessionKey, SessionStatus, StatusData, Tier,
};

use crate::dto::{
    AckDto, ActionDto, BridgeError, CapabilityDto, CappingDto, CappingStatusDto, ChatKindDto,
    ChatPage, ChatRef, ChatRowDto, ClearResultDto, ConnectionDto, Cursor, Direction,
    DisconnectReasonDto, EngineDto, ErrorCode, FailedEventDto, FailedReasonDto, FailureDto,
    HighlightDto, InboxQuery, KeyProblemDto, KeyScopeDto, MeDto, MediaDto, MediaFileDto,
    MediaStateDto, MediaVariant, MessageCappingDto, MessageDto, MessageKindDto, MessagePage,
    MsgRef, PersonDto, PreviewDto, ProbeStateDto, ProbeStepDto, QuotedDto, ReachoutTimelockDto,
    ReactionDto, SearchHitDto, SearchPageDto, SearchQueryDto, ServerDto, SessionActionDto,
    SessionDetailDto, SessionDto, SessionRef, SessionStatusDto, SessionUnreadDto, SnippetDto,
    StatusChangeDto, StatusDataDto, StorageUsageDto, SupportDto, TierDto, TimelockDto, UiEvent,
    UnreadSummaryDto, UnsupportedReasonDto,
};

// ---- From Dart -----------------------------------------------------------------

/// The core's action for the one Dart names.
pub(crate) fn session_action(action: SessionActionDto) -> SessionAction {
    match action {
        SessionActionDto::Start => SessionAction::Start,
        SessionActionDto::Stop => SessionAction::Stop,
        SessionActionDto::Restart => SessionAction::Restart,
        SessionActionDto::Logout { purge_apps } => SessionAction::Logout { purge_apps },
        SessionActionDto::Delete => SessionAction::Delete,
    }
}

/// The server with this id.
pub(crate) fn server_id(text: &str) -> Result<ServerId, BridgeError> {
    text.parse()
        .map_err(|_| BridgeError::new(ErrorCode::InvalidInput, "not a server id"))
}

/// The session with this name.
pub(crate) fn session_key(session: SessionRef) -> Result<SessionKey, BridgeError> {
    let SessionRef { server_id, name } = session;
    Ok(SessionKey {
        server: self::server_id(&server_id)?,
        name,
    })
}

/// The chat with this id.
pub(crate) fn chat_ref(chat: ChatRef) -> Result<core::ChatRef, BridgeError> {
    let ChatRef {
        server_id,
        session: name,
        chat_id,
    } = chat;
    // The error doesn't repeat the id: it can be a phone number.
    let chat_id = ChatId::parse(&chat_id)
        .map_err(|_| BridgeError::new(ErrorCode::InvalidInput, "not a chat id"))?;
    Ok(core::ChatRef {
        session: session_key(SessionRef { server_id, name })?,
        chat_id,
    })
}

/// The DTO of a chat.
fn chat_ref_dto(chat: core::ChatRef) -> ChatRef {
    let core::ChatRef { session, chat_id } = chat;
    let SessionRef { server_id, name } = session_ref(session);
    ChatRef {
        server_id,
        session: name,
        chat_id: chat_id.to_string(),
    }
}

// ---- The inbox and its threads (spec M3-08) -------------------------------------

/// What an inbox cursor starts with: its list, and the version of its text.
const CHAT_CURSOR: &str = "c1";

/// What a thread cursor starts with. `m3`'s keyset has where a message
/// sorts in its second (spec M3-06e), and names its chat after it, as `m2`
/// did (spec M3-08b, R2). `m2` and `m1`, from before, are refused: Dart
/// starts again from the newest page.
const MESSAGE_CURSOR: &str = "m3";

/// The core's query for the one Dart sends.
pub(crate) fn inbox_query(query: InboxQuery) -> Result<inbox::InboxQuery, BridgeError> {
    let InboxQuery {
        sessions,
        unread_only,
        groups_only,
        label_id,
        archived,
        cursor,
        limit,
    } = query;
    Ok(inbox::InboxQuery {
        sessions: sessions
            .into_iter()
            .map(session_key)
            .collect::<Result<_, _>>()?,
        unread_only,
        groups_only,
        label_id,
        archived,
        cursor: cursor.map(chat_cursor).transpose()?,
        limit,
    })
}

/// A cursor's text: its kind, then the numbers of its keyset, then what it
/// is for, when it is for one chat only, each after a `:`. Dart never reads
/// it (design notes), so the keyset can change later with the version in
/// the kind.
fn cursor_text<const N: usize>(kind: &str, keyset: [i64; N], scope: Option<&str>) -> Cursor {
    let mut parts = vec![kind.to_owned()];
    parts.extend(keyset.iter().map(ToString::to_string));
    parts.extend(scope.map(str::to_owned));
    Cursor {
        value: parts.join(":"),
    }
}

/// A cursor of `kind` that isn't one.
fn not_a_cursor() -> BridgeError {
    BridgeError::new(ErrorCode::InvalidInput, "not a cursor of this list")
}

/// The `N` numbers of a cursor of `kind`, and what it is for: the rest of
/// its text, if there is any.
fn cursor_parts<'c, const N: usize>(
    kind: &str,
    cursor: &'c Cursor,
) -> Result<([i64; N], Option<&'c str>), BridgeError> {
    let mut parts = cursor.value.splitn(N + 2, ':');
    if parts.next() != Some(kind) {
        return Err(not_a_cursor());
    }
    let mut keyset = [0; N];
    for number in &mut keyset {
        *number = parts
            .next()
            .and_then(|part| part.parse().ok())
            .ok_or_else(not_a_cursor)?;
    }
    Ok((keyset, parts.next()))
}

/// The text that names `chat` in its thread's cursors: the server, the
/// chat's id, then the session, whose name can hold anything. A server id
/// has no `:`. A chat id has exactly one `@`: its user part may hold `:`
/// but never `@`, and its suffix is one of a fixed set without `:`. So the
/// chat id ends at the first `:` after its `@`, the text splits one way
/// only, and no two chats have the same text.
///
/// It is of the chat as Dart names it, parsed but not resolved through the
/// alias table: the same id in another form, such as `@s.whatsapp.net`,
/// has the same text, but the `@lid` and `@c.us` ids of one person don't.
/// With the chat named the other way, the cursor is `InvalidInput`, and
/// Dart starts again from the newest page.
fn chat_scope(chat: &core::ChatRef) -> String {
    let core::ChatRef { session, chat_id } = chat;
    format!("{}:{chat_id}:{}", session.server, session.name)
}

/// Where an inbox page goes on, for Dart.
pub(crate) fn chat_cursor_dto(cursor: ChatCursor) -> Cursor {
    let ChatCursor { last_ts, pk } = cursor;
    cursor_text(CHAT_CURSOR, [last_ts, pk.get()], None)
}

/// The core's inbox cursor for the one Dart sends back.
pub(crate) fn chat_cursor(cursor: Cursor) -> Result<ChatCursor, BridgeError> {
    let ([last_ts, pk], scope) = cursor_parts(CHAT_CURSOR, &cursor)?;
    if scope.is_some() {
        return Err(not_a_cursor());
    }
    Ok(ChatCursor {
        last_ts,
        pk: inbox::ChatPk::new(pk),
    })
}

/// Where a thread page of `chat` goes on, for Dart. The cursor names the
/// chat (spec M3-08b, R2).
pub(crate) fn message_cursor_dto(cursor: MessageCursor, chat: &core::ChatRef) -> Cursor {
    let MessageCursor { ts, ord, pk } = cursor;
    cursor_text(MESSAGE_CURSOR, [ts, ord, pk.get()], Some(&chat_scope(chat)))
}

/// The core's thread cursor for the one Dart sends back with `chat`. One
/// of another chat is `InvalidInput`, like one of the wrong kind (spec
/// M3-08b, R2): its keyset would page `chat` from a place in another.
pub(crate) fn message_cursor(
    cursor: Cursor,
    chat: &core::ChatRef,
) -> Result<MessageCursor, BridgeError> {
    let ([ts, ord, pk], scope) = cursor_parts(MESSAGE_CURSOR, &cursor)?;
    match scope {
        None => return Err(not_a_cursor()),
        // The error doesn't repeat either chat: their ids can be phone
        // numbers.
        Some(scope) if scope != chat_scope(chat) => {
            return Err(BridgeError::new(
                ErrorCode::InvalidInput,
                "a cursor of another chat",
            ));
        }
        Some(_) => {}
    }
    Ok(MessageCursor {
        ts,
        ord,
        pk: inbox::MessagePk::new(pk),
    })
}

// ---- Search (spec M3-21) -----------------------------------------------------

/// What a search cursor starts with: its list, and the version of its text.
const SEARCH_CURSOR: &str = "s1";

/// The core's query for the one Dart sends, and the text that names the
/// query in its cursors ([`search_scope`]). A cursor of another query is
/// `InvalidInput`: its keyset would page this one from a place in the
/// other's results.
pub(crate) fn search_query(
    query: SearchQueryDto,
) -> Result<(search::SearchQuery, String), BridgeError> {
    let SearchQueryDto {
        text,
        sessions,
        chat,
        sender,
        from_ts,
        to_ts,
        cursor,
        limit,
    } = query;
    let sessions: Vec<SessionKey> = sessions
        .into_iter()
        .map(session_key)
        .collect::<Result<_, _>>()?;
    let chat = chat.map(chat_ref).transpose()?;
    // White space around the sender isn't part of it, and a blank one is
    // none: the same query, whose cursors are the same (review 2, L6).
    let sender = sender
        .as_deref()
        .map(str::trim)
        .filter(|sender| !sender.is_empty())
        .map(str::to_owned);
    let scope = search_scope(
        &text,
        &sessions,
        chat.as_ref(),
        sender.as_deref(),
        from_ts,
        to_ts,
    );
    let cursor = cursor
        .map(|cursor| search_cursor(cursor, &scope))
        .transpose()?;
    let query = search::SearchQuery {
        text,
        sessions,
        chat,
        sender,
        from_ts,
        to_ts,
        cursor,
        limit,
    };
    Ok((query, scope))
}

/// The text that names a search in its cursors: FNV-1a (64 bits, in hex)
/// of everything the query has but its cursor and limit, each part with its
/// length first, so no two queries run together. Dart never reads it, and
/// a cursor lives no longer than the app, so it needs no other stability.
/// The ids are parsed first: the same chat named two ways, such as by
/// `@s.whatsapp.net` and `@c.us`, is the same query.
fn search_scope(
    text: &str,
    sessions: &[SessionKey],
    chat: Option<&core::ChatRef>,
    sender: Option<&str>,
    from_ts: Option<i64>,
    to_ts: Option<i64>,
) -> String {
    const OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01B3;
    let mut hash = OFFSET;
    let mut add = |bytes: &[u8]| {
        for byte in u64::try_from(bytes.len())
            .unwrap_or(u64::MAX)
            .to_le_bytes()
            .iter()
            .chain(bytes)
        {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(PRIME);
        }
    };
    add(text.as_bytes());
    add(&u64::try_from(sessions.len())
        .unwrap_or(u64::MAX)
        .to_le_bytes());
    for session in sessions {
        add(session.server.to_string().as_bytes());
        add(session.name.as_bytes());
    }
    match chat {
        Some(chat) => add(chat_scope(chat).as_bytes()),
        None => add(b"-"),
    }
    match sender {
        Some(sender) => {
            add(b"+");
            add(sender.as_bytes());
        }
        None => add(b"-"),
    }
    for bound in [from_ts, to_ts] {
        match bound {
            Some(ts) => add(&ts.to_le_bytes()),
            None => add(b"-"),
        }
    }
    format!("{hash:016x}")
}

/// Where a search page goes on, for Dart. The cursor names its query.
pub(crate) fn search_cursor_dto(cursor: MessageCursor, scope: &str) -> Cursor {
    let MessageCursor { ts, ord, pk } = cursor;
    cursor_text(SEARCH_CURSOR, [ts, ord, pk.get()], Some(scope))
}

/// The core's search cursor for the one Dart sends back with the query of
/// `scope`. One of another query is `InvalidInput`, like one of the wrong
/// kind.
pub(crate) fn search_cursor(cursor: Cursor, scope: &str) -> Result<MessageCursor, BridgeError> {
    let ([ts, ord, pk], of) = cursor_parts(SEARCH_CURSOR, &cursor)?;
    match of {
        None => return Err(not_a_cursor()),
        // The error doesn't repeat either query: they are what the user
        // typed.
        Some(of) if of != scope => {
            return Err(BridgeError::new(
                ErrorCode::InvalidInput,
                "a cursor of another search",
            ));
        }
        Some(_) => {}
    }
    Ok(MessageCursor {
        ts,
        ord,
        pk: inbox::MessagePk::new(pk),
    })
}

/// A search page, with its cursor for the query of `scope`.
pub(crate) fn search_page(page: search::SearchPage, scope: &str) -> SearchPageDto {
    let search::SearchPage { items, next, total } = page;
    SearchPageDto {
        items: items.into_iter().map(search_hit).collect(),
        next: next.map(|next| search_cursor_dto(next, scope)),
        total,
    }
}

fn search_hit(hit: search::SearchHit) -> SearchHitDto {
    let search::SearchHit {
        msg,
        chat,
        chat_name,
        session_name,
        session_color,
        sender_name,
        ts,
        snippet,
    } = hit;
    let search::Snippet { text, highlights } = snippet;
    SearchHitDto {
        msg: msg_ref(msg),
        chat: chat_ref_dto(chat),
        chat_name,
        session_name,
        session_color,
        sender_name,
        ts,
        snippet: SnippetDto {
            text,
            highlights: highlights
                .into_iter()
                .map(|search::Highlight { start, end }| HighlightDto { start, end })
                .collect(),
        },
    }
}

/// The core's direction for the one Dart names.
pub(crate) fn direction(direction: Direction) -> inbox::Direction {
    match direction {
        Direction::Older => inbox::Direction::Older,
        Direction::Newer => inbox::Direction::Newer,
    }
}

/// The message Dart names, in `chat`'s session.
pub(crate) fn message_id(msg: MsgRef, chat: &core::ChatRef) -> Result<MessageId, BridgeError> {
    let MsgRef {
        server_id,
        session: name,
        msg_id,
    } = msg;
    let session = session_key(SessionRef { server_id, name })?;
    if session != chat.session {
        return Err(BridgeError::new(
            ErrorCode::InvalidInput,
            "the message isn't of the chat's session",
        ));
    }
    // The error doesn't repeat the id: it holds a phone number.
    MessageId::parse(&msg_id)
        .map_err(|_| BridgeError::new(ErrorCode::InvalidInput, "not a message id"))
}

/// A stored message, for Dart.
pub(crate) fn msg_ref(msg: MessageRef) -> MsgRef {
    let MessageRef { session, id } = msg;
    let SessionRef { server_id, name } = session_ref(session);
    MsgRef {
        server_id,
        session: name,
        msg_id: id.canonical_string(),
    }
}

/// An inbox page.
pub(crate) fn chat_page(page: inbox::ChatPage) -> ChatPage {
    let inbox::ChatPage { items, next } = page;
    ChatPage {
        items: items.into_iter().map(chat_row).collect(),
        next: next.map(chat_cursor_dto),
    }
}

/// An inbox row, with its session's name.
pub(crate) fn chat_row(row: ChatRow) -> ChatRowDto {
    let ChatRow {
        chat,
        pk,
        kind,
        display_name,
        avatar_path,
        session_color,
        last_ts,
        preview,
        unread,
        unread_mentions,
        archived,
        muted,
    } = row;
    let chat = chat_ref_dto(chat);
    ChatRowDto {
        session_name: chat.session.clone(),
        chat,
        pk: pk.get(),
        kind: chat_kind(kind),
        display_name,
        avatar_path,
        session_color,
        last_ts,
        preview: preview.map(self::preview),
        unread,
        unread_mentions,
        archived,
        muted,
    }
}

fn preview(preview: Preview) -> PreviewDto {
    let Preview {
        kind,
        text,
        from_me,
        sender_name,
        ack,
        revoked,
    } = preview;
    PreviewDto {
        kind: message_kind(kind),
        text,
        from_me,
        sender_name,
        ack: ack.map(self::ack),
        revoked,
    }
}

/// A thread page of `chat`.
pub(crate) fn message_page(page: inbox::MessagePage, chat: &core::ChatRef) -> MessagePage {
    let inbox::MessagePage {
        items,
        older,
        newer,
    } = page;
    MessagePage {
        items: items.into_iter().map(message).collect(),
        older: older.map(|cursor| message_cursor_dto(cursor, chat)),
        newer: newer.map(|cursor| message_cursor_dto(cursor, chat)),
    }
}

/// The DTO of a message, as [`message_page`] has it.
pub(crate) fn message(view: MessageView) -> MessageDto {
    let MessageView {
        pk,
        id,
        from_me,
        sender,
        ts,
        kind,
        body,
        mentions,
        ack,
        failed,
        edited,
        revoked,
        quoted,
        reactions,
        media,
    } = view;
    MessageDto {
        pk: pk.get(),
        msg_id: id.canonical_string(),
        from_me,
        sender: sender.map(person),
        ts,
        kind: message_kind(kind),
        body,
        mentions: mentions.into_iter().map(person).collect(),
        ack: ack.map(self::ack),
        failed,
        edited,
        revoked,
        quoted: quoted.map(self::quoted),
        reactions: reactions.into_iter().map(reaction).collect(),
        media: media.map(self::media),
        // Later tasks read these (spec M3-08, R7).
        location: None,
        vcards: None,
        poll: None,
        system: None,
    }
}

fn person(person: Person) -> PersonDto {
    let Person { id, display_name } = person;
    PersonDto {
        id: id.to_string(),
        display_name,
    }
}

fn quoted(quoted: Quoted) -> QuotedDto {
    let Quoted {
        msg,
        sender_name,
        body,
        kind,
    } = quoted;
    QuotedDto {
        msg: msg.map(msg_ref),
        sender_name,
        body,
        kind: message_kind(kind),
    }
}

fn reaction(reaction: ReactionCount) -> ReactionDto {
    let ReactionCount { emoji, count, mine } = reaction;
    ReactionDto { emoji, count, mine }
}

fn media(media: MediaInfo) -> MediaDto {
    let MediaInfo {
        mime,
        filename,
        size,
        width,
        height,
        duration_ms,
        state,
        path,
        thumb_path,
    } = media;
    MediaDto {
        mime,
        filename,
        size,
        width,
        height,
        duration_ms,
        state: media_state(state),
        path,
        thumb_path,
    }
}

fn message_kind(kind: MessageKind) -> MessageKindDto {
    match kind {
        MessageKind::Text => MessageKindDto::Text,
        MessageKind::Image => MessageKindDto::Image,
        MessageKind::Video => MessageKindDto::Video,
        MessageKind::Voice => MessageKindDto::Voice,
        MessageKind::Audio => MessageKindDto::Audio,
        MessageKind::Document => MessageKindDto::Document,
        MessageKind::Sticker => MessageKindDto::Sticker,
        MessageKind::Location => MessageKindDto::Location,
        MessageKind::VCard => MessageKindDto::VCard,
        MessageKind::Poll => MessageKindDto::Poll,
        MessageKind::System => MessageKindDto::System,
        MessageKind::Unknown => MessageKindDto::Unknown,
    }
}

fn ack(ack: Ack) -> AckDto {
    match ack {
        Ack::Error => AckDto::Error,
        Ack::Pending => AckDto::Pending,
        Ack::Server => AckDto::Server,
        Ack::Device => AckDto::Device,
        Ack::Read => AckDto::Read,
        Ack::Played => AckDto::Played,
    }
}

fn chat_kind(kind: ChatKind) -> ChatKindDto {
    match kind {
        ChatKind::Direct => ChatKindDto::Direct,
        ChatKind::Group => ChatKindDto::Group,
        ChatKind::Channel => ChatKindDto::Channel,
        ChatKind::Broadcast => ChatKindDto::Broadcast,
        ChatKind::Status => ChatKindDto::Status,
    }
}

fn media_state(state: MediaState) -> MediaStateDto {
    match state {
        MediaState::NotDownloaded => MediaStateDto::NotDownloaded,
        MediaState::Ready => MediaStateDto::Ready,
        MediaState::Failed => MediaStateDto::Failed,
        MediaState::Unavailable => MediaStateDto::Unavailable,
    }
}

/// The message Dart names.
pub(crate) fn message_ref(msg: MsgRef) -> Result<MessageRef, BridgeError> {
    let MsgRef {
        server_id,
        session: name,
        msg_id,
    } = msg;
    let session = session_key(SessionRef { server_id, name })?;
    // The error doesn't repeat the id: it holds a phone number.
    let id = MessageId::parse(&msg_id)
        .map_err(|_| BridgeError::new(ErrorCode::InvalidInput, "not a message id"))?;
    Ok(MessageRef { session, id })
}

/// The core's variant for the one Dart names.
pub(crate) fn media_variant(variant: MediaVariant) -> media::MediaVariant {
    match variant {
        MediaVariant::Original => media::MediaVariant::Original,
        MediaVariant::Thumb => media::MediaVariant::Thumb,
        MediaVariant::Preview => media::MediaVariant::Preview,
    }
}

/// The variant Dart names for the core's.
fn media_variant_dto(variant: media::MediaVariant) -> MediaVariant {
    match variant {
        media::MediaVariant::Original => MediaVariant::Original,
        media::MediaVariant::Thumb => MediaVariant::Thumb,
        media::MediaVariant::Preview => MediaVariant::Preview,
    }
}

/// A media file, for Dart.
pub(crate) fn media_file(file: media::MediaFile) -> MediaFileDto {
    let media::MediaFile {
        path,
        width,
        height,
        bytes,
        mime,
    } = file;
    MediaFileDto {
        path,
        width,
        height,
        bytes,
        mime,
    }
}

/// A count of bytes or files, for Dart's `int`: one past `i64::MAX` is
/// `i64::MAX`.
fn dart_int(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

/// How much disk Switchloft uses, for Dart (spec M3-13, R1).
pub(crate) fn storage_usage(usage: storage::StorageUsage) -> StorageUsageDto {
    let storage::StorageUsage {
        media_bytes,
        media_files,
        db_bytes,
        cap_bytes,
    } = usage;
    StorageUsageDto {
        media_bytes: dart_int(media_bytes),
        media_files: dart_int(media_files),
        db_bytes: dart_int(db_bytes),
        cap_bytes: dart_int(cap_bytes),
    }
}

/// What clearing the media cache did, for Dart (spec M3-13, R6, R7).
pub(crate) fn cleared(cleared: storage::Cleared) -> ClearResultDto {
    let storage::Cleared {
        freed_bytes,
        skipped_files,
    } = cleared;
    ClearResultDto {
        freed_bytes: dart_int(freed_bytes),
        skipped_files: dart_int(skipped_files),
    }
}

// ---- Events --------------------------------------------------------------------

/// The events for Dart: none for one that no screen shows yet.
pub(crate) fn event(event: core::UiEvent) -> Vec<UiEvent> {
    let one = match event {
        // Only where each chat goes: Dart reads the rows it shows with
        // `chat_rows`, whose name, colour and preview need the store.
        core::UiEvent::ChatsUpsert { chats } => return chat_changes(chats),
        // Only which messages changed (spec M3-10, R10): Dart reads the ones
        // it shows with `message_rows`, whose DTOs need the store, such as a
        // message's sender and quote. A patch's reactions are read the same
        // way.
        core::UiEvent::MessagesUpsert { messages } => return message_changes(messages),
        core::UiEvent::MessagePatch {
            message,
            reactions: _,
        } => return message_changes(vec![message]),
        // The sync progress UI brings its DTO, also for a jump's progress in
        // a chat (#71). Until then the thread shows a jump's progress
        // without a count (spec M3-10, R4).
        core::UiEvent::SyncProgress { .. } => return Vec::new(),
        core::UiEvent::ServerChanged { server } => UiEvent::ServerChanged(self::server(server)),
        core::UiEvent::SessionUpsert { session } => UiEvent::SessionUpsert(self::session(session)),
        core::UiEvent::SessionStatus {
            session,
            status,
            data,
            status_at,
        } => UiEvent::SessionStatus {
            session: session_ref(session),
            status: self::status(status),
            status_data: status_data(data),
            status_at,
        },
        core::UiEvent::SessionRemoved { session } => UiEvent::SessionRemoved(session_ref(session)),
        core::UiEvent::ChatRemoved { chat, merged_into } => {
            return chat_removed(chat, merged_into);
        }
        core::UiEvent::ThreadChanged { chat } => return thread_changed(chat),
        core::UiEvent::MediaReady {
            msg,
            variant,
            path,
            width,
            height,
        } => UiEvent::MediaReady {
            msg: msg_ref(msg),
            variant: media_variant_dto(variant),
            path,
            width,
            height,
        },
    };
    vec![one]
}

/// One `ChatChanged` for each of `chats` that the inbox can list, in their
/// order: where it goes, and nothing of the chat itself.
fn chat_changes(chats: Vec<core::StoredChat>) -> Vec<UiEvent> {
    chats
        .into_iter()
        .filter(|stored| inbox::listed_in_inbox(&stored.chat.chat_id))
        .map(|stored| UiEvent::ChatChanged {
            chat: chat_ref_dto(core::ChatRef {
                session: stored.chat.session,
                chat_id: stored.chat.chat_id,
            }),
            last_ts: stored.chat.last_ts,
            pk: stored.pk.get(),
        })
        .collect()
}

/// The most message row ids one `MessagesChanged` tells. Past it, its list
/// is empty: Dart reads again what it shows.
pub(crate) const MAX_TOLD_MESSAGES: usize = 500;

/// The row ids a `MessagesChanged` tells of `pks`: each once, in the order
/// they first come; none, meaning "every message", past
/// [`MAX_TOLD_MESSAGES`].
pub(crate) fn told_messages(pks: Vec<i64>) -> Vec<i64> {
    let mut seen = HashSet::with_capacity(pks.len());
    let mut told = Vec::with_capacity(pks.len().min(MAX_TOLD_MESSAGES));
    for pk in pks {
        if seen.insert(pk) {
            if told.len() == MAX_TOLD_MESSAGES {
                return Vec::new();
            }
            told.push(pk);
        }
    }
    told
}

/// One `MessagesChanged` for each chat of `messages` that the inbox can
/// list, in the order each chat first comes, with its messages' row ids in
/// theirs, each once. Past
/// [`MAX_TOLD_MESSAGES`] row ids a
/// chat's list is empty: Dart reads again what it shows. Nothing of the
/// messages themselves goes with it.
fn message_changes(messages: Vec<core::StoredMessage>) -> Vec<UiEvent> {
    let mut chats: Vec<(core::ChatRef, Vec<i64>)> = Vec::new();
    let mut places: HashMap<core::ChatRef, usize> = HashMap::new();
    for stored in messages {
        let core::StoredMessage { pk, message, .. } = stored;
        if !inbox::listed_in_inbox(&message.chat_id) {
            continue;
        }
        let chat = core::ChatRef {
            session: message.session,
            chat_id: message.chat_id,
        };
        // Only a chat's first message clones its id.
        let place = match places.get(&chat) {
            Some(&place) => place,
            None => {
                places.insert(chat.clone(), chats.len());
                chats.push((chat, Vec::new()));
                chats.len() - 1
            }
        };
        if let Some((_, pks)) = chats.get_mut(place) {
            pks.push(pk.get());
        }
    }
    chats
        .into_iter()
        .map(|(chat, pks)| UiEvent::MessagesChanged {
            chat: chat_ref_dto(chat),
            pks: told_messages(pks),
        })
        .collect()
}

/// A chat that is gone, and, when it was merged into another, that the
/// survivor's messages changed, all of them: the merge moved the old chat's
/// messages into it (and kept one of each duplicate) without an event of
/// its own (spec M3-10, R10). A view of the survivor reads again what it
/// shows.
fn chat_removed(chat: core::ChatRef, merged_into: Option<core::ChatRef>) -> Vec<UiEvent> {
    let survivor = merged_into
        .as_ref()
        .filter(|into| inbox::listed_in_inbox(&into.chat_id))
        .map(|into| UiEvent::MessagesChanged {
            chat: chat_ref_dto(into.clone()),
            pks: Vec::new(),
        });
    let removed = UiEvent::ChatRemoved {
        chat: chat_ref_dto(chat),
        merged_into: merged_into.map(chat_ref_dto),
    };
    std::iter::once(removed).chain(survivor).collect()
}

/// A chat whose messages changed in a way no event told, such as a merge
/// without the old chat's row (spec M3-03b, R2): all of them, as after a
/// [`chat_removed`] with a survivor. A view of it reads again what it shows.
fn thread_changed(chat: core::ChatRef) -> Vec<UiEvent> {
    if !inbox::listed_in_inbox(&chat.chat_id) {
        return Vec::new();
    }
    vec![UiEvent::MessagesChanged {
        chat: chat_ref_dto(chat),
        pks: Vec::new(),
    }]
}

/// How far the `add_server` call with this id got.
pub(crate) fn progress(request_id: String, step: ProbeStep, state: StepState) -> UiEvent {
    UiEvent::ProbeProgress {
        request_id,
        step: match step {
            ProbeStep::Normalize => ProbeStepDto::Normalize,
            ProbeStep::Ping => ProbeStepDto::Ping,
            ProbeStep::Version => ProbeStepDto::Version,
            ProbeStep::Sessions => ProbeStepDto::Sessions,
            ProbeStep::SaveKey => ProbeStepDto::SaveKey,
            ProbeStep::Connect => ProbeStepDto::Connect,
        },
        state: match state {
            StepState::Running => ProbeStateDto::Running,
            StepState::Done => ProbeStateDto::Done,
            StepState::Failed => ProbeStateDto::Failed,
        },
    }
}

// ---- Servers -------------------------------------------------------------------

/// A server, without the name of its keychain entry.
pub(crate) fn server(view: ServerView) -> ServerDto {
    let ServerView {
        server,
        state,
        session_count,
    } = view;
    let Server {
        id,
        name,
        base_url,
        engine,
        version,
        tier,
        worker_id,
        key_ref: _,
        key_scope,
        // Always the same so far, and no screen shows them.
        tls_mode: _,
        ssh_profile_id: _,
        insecure_http,
        last_seen_at,
    } = server;
    ServerDto {
        id: id.to_string(),
        name,
        base_url,
        engine: self::engine(engine),
        version: version.map(|version| version.as_str().to_owned()),
        tier: self::tier(tier),
        worker_id,
        key_scope: key_scope
            .as_deref()
            .and_then(KeyScope::parse)
            .map(|scope| match scope {
                KeyScope::Admin => KeyScopeDto::Admin,
                KeyScope::Session(name) => KeyScopeDto::Session { name },
            }),
        connection: connection(state),
        insecure_http,
        session_count,
        last_seen_at,
    }
}

fn engine(engine: Engine) -> EngineDto {
    match engine {
        Engine::Webjs => EngineDto::Webjs,
        Engine::Wpp => EngineDto::Wpp,
        Engine::Noweb => EngineDto::Noweb,
        Engine::Gows => EngineDto::Gows,
        Engine::Unknown => EngineDto::Unknown,
    }
}

fn tier(tier: Tier) -> TierDto {
    match tier {
        Tier::Core => TierDto::Core,
        Tier::Plus => TierDto::Plus,
        Tier::Unknown => TierDto::Unknown,
    }
}

fn connection(state: Option<ServerState>) -> ConnectionDto {
    match state {
        None => ConnectionDto::NotStarted,
        Some(ServerState::Connecting) => ConnectionDto::Connecting,
        Some(ServerState::Connected) => ConnectionDto::Connected,
        Some(ServerState::Reconnecting { attempt, reason }) => ConnectionDto::Reconnecting {
            attempt,
            reason: disconnect_reason(&reason),
        },
        Some(ServerState::AuthFailed) => ConnectionDto::AuthFailed,
        Some(ServerState::KeyMissing) => ConnectionDto::KeyMissing,
        Some(ServerState::KeyUnavailable(error)) => ConnectionDto::KeyUnavailable {
            problem: key_problem(KeyProblem::from(&error)),
        },
        Some(ServerState::Unusable) => ConnectionDto::Unusable,
    }
}

/// Without the texts: they come from the server or the OS, in no language the
/// user picked.
fn disconnect_reason(reason: &DisconnectReason) -> DisconnectReasonDto {
    match reason {
        DisconnectReason::Unauthorized => DisconnectReasonDto::Unauthorized,
        DisconnectReason::Forbidden => DisconnectReasonDto::Forbidden,
        DisconnectReason::HandshakeRejected { status } => {
            DisconnectReasonDto::Rejected { status: *status }
        }
        DisconnectReason::Closed { code, reason: _ } => DisconnectReasonDto::Closed { code: *code },
        DisconnectReason::PingTimeout => DisconnectReasonDto::TimedOut,
        DisconnectReason::Network { message: _ } => DisconnectReasonDto::Network,
        DisconnectReason::ReconnectRequested => DisconnectReasonDto::Reopening,
    }
}

fn key_problem(problem: KeyProblem) -> KeyProblemDto {
    match problem {
        KeyProblem::Locked => KeyProblemDto::Locked,
        KeyProblem::AccessDenied => KeyProblemDto::AccessDenied,
        KeyProblem::NoKeychain => KeyProblemDto::NoKeychain,
        // `KeyProblem` can get more cases.
        _ => KeyProblemDto::Failed,
    }
}

// ---- Sessions ------------------------------------------------------------------

fn session_ref(key: SessionKey) -> SessionRef {
    let SessionKey { server, name } = key;
    SessionRef {
        server_id: server.to_string(),
        name,
    }
}

/// A session.
pub(crate) fn session(view: SessionView) -> SessionDto {
    let SessionView {
        key: SessionKey { server, name },
        status,
        data,
        status_at,
        me_id,
        // The same account under another id. No screen shows it.
        me_lid: _,
        me_pushname,
        metadata_json,
        color,
        last_activity_at,
        unread,
    } = view;
    SessionDto {
        server_id: server.to_string(),
        name,
        status: self::status(status),
        status_data: status_data(data),
        status_at,
        me_id: me_id.map(|id| id.to_string()),
        me_pushname,
        metadata: metadata_json,
        color,
        last_activity_at,
        unread_chats: unread.chats,
        unread_messages: unread.messages,
        unread_mentions: unread.mentions,
    }
}

/// Every session's unread counts, and their sums (spec M3-07, R7).
pub(crate) fn unread_summary(summary: UnreadSummary) -> UnreadSummaryDto {
    let UnreadSummary { per_session, total } = summary;
    let per_session = per_session
        .into_iter()
        .map(|(key, unread)| SessionUnreadDto {
            session: session_ref(key),
            unread_chats: unread.chats,
            unread_messages: unread.messages,
            unread_mentions: unread.mentions,
        })
        .collect();
    UnreadSummaryDto {
        per_session,
        total_chats: total.chats,
        total_messages: total.messages,
        total_mentions: total.mentions,
    }
}

/// A session's detail (spec M2-03). Open sets go as the strings WAHA sent,
/// and every time keeps its unit, which its name says (R7).
pub(crate) fn session_detail(detail: SessionDetail) -> SessionDetailDto {
    let SessionDetail {
        key: SessionKey { server, name },
        status,
        status_at,
        metadata_json,
        color,
        last_activity_at,
        me,
        engine,
        version,
        tier,
        assigned_worker,
        timelock,
        capping,
        failure,
        history,
    } = detail;
    SessionDetailDto {
        server_id: server.to_string(),
        name,
        status: self::status(status),
        status_at_ms: status_at,
        metadata: metadata_json,
        color,
        last_activity_at_s: last_activity_at,
        me: me.map(self::me),
        engine: self::engine(engine),
        waha_version: version.map(|version| version.as_str().to_owned()),
        tier: self::tier(tier),
        assigned_worker,
        timelock: timelock.map(|timelock| {
            let ReachoutTimelock {
                enforcement_type,
                is_active,
                time_enforcement_ends,
            } = timelock;
            TimelockDto {
                active: is_active,
                ends_at_s: time_enforcement_ends,
                enforcement_type,
            }
        }),
        capping: capping.map(|capping| {
            let MessageCapping {
                capping_status,
                total_quota,
                used_quota,
                cycle_start,
                cycle_end,
                // Only informational.
                mv_status: _,
                ote_status: _,
            } = capping;
            CappingDto {
                status: capping_status.as_str().to_owned(),
                total: total_quota,
                used: used_quota,
                cycle_start_s: cycle_start,
                cycle_end_s: cycle_end,
            }
        }),
        failure: failure.map(self::failure),
        history: history.into_iter().map(status_change).collect(),
    }
}

fn me(me: Me) -> MeDto {
    let Me {
        id,
        lid,
        jid,
        push_name,
    } = me;
    MeDto {
        id: id.to_string(),
        lid: lid.map(|lid| lid.to_string()),
        jid,
        push_name,
    }
}

/// The reason as it came: `Expire` unchanged, and the whole of it as text.
fn failure(reason: FailedReason) -> FailureDto {
    let FailedReason {
        event,
        reason,
        code,
        expire,
        // In `raw` too.
        message: _,
        raw,
    } = reason;
    FailureDto {
        event: event.as_str().to_owned(),
        code,
        reason_code: reason,
        expire_ns: expire,
        raw_json: raw.to_string(),
    }
}

fn status_change(item: HistoryItem) -> StatusChangeDto {
    let HistoryItem {
        status,
        ts_ms,
        reason_event,
    } = item;
    StatusChangeDto {
        status: self::status(status),
        ts_ms,
        reason_event: reason_event.map(|event| event.as_str().to_owned()),
    }
}

fn status(status: SessionStatus) -> SessionStatusDto {
    match status {
        SessionStatus::Stopped => SessionStatusDto::Stopped,
        SessionStatus::Starting => SessionStatusDto::Starting,
        SessionStatus::ScanQrCode => SessionStatusDto::ScanQrCode,
        SessionStatus::PasskeyRequired => SessionStatusDto::PasskeyRequired,
        SessionStatus::PasskeyConfirmationRequired => SessionStatusDto::PasskeyConfirmationRequired,
        SessionStatus::Working => SessionStatusDto::Working,
        SessionStatus::Failed => SessionStatusDto::Failed,
        SessionStatus::Unknown(status) => SessionStatusDto::Unknown { status },
    }
}

fn status_data(data: StatusData) -> StatusDataDto {
    match data {
        // The core keeps the last two back already (`SessionView::data`). They
        // end here if they ever come: a challenge is a secret until it is
        // signed, and unknown data can be anything.
        StatusData::None | StatusData::PasskeyChallenge(_) | StatusData::Raw(_) => {
            StatusDataDto::None
        }
        StatusData::PasskeyConfirmation { code } => StatusDataDto::PasskeyConfirmation { code },
        StatusData::Working {
            reachout_timelock,
            message_capping,
        } => StatusDataDto::Restricted {
            reachout_timelock: reachout_timelock.map(self::reachout_timelock),
            message_capping: message_capping.map(self::message_capping),
        },
        StatusData::Failed { reason } => StatusDataDto::Failed {
            reason: reason.map(failed_reason),
        },
    }
}

fn reachout_timelock(timelock: ReachoutTimelock) -> ReachoutTimelockDto {
    let ReachoutTimelock {
        enforcement_type,
        is_active,
        time_enforcement_ends,
    } = timelock;
    ReachoutTimelockDto {
        enforcement_type,
        is_active,
        ends_at: time_enforcement_ends,
    }
}

fn message_capping(capping: MessageCapping) -> MessageCappingDto {
    let MessageCapping {
        capping_status,
        total_quota,
        used_quota,
        cycle_start,
        cycle_end,
        // Only informational.
        mv_status: _,
        ote_status: _,
    } = capping;
    MessageCappingDto {
        status: match capping_status {
            CappingStatus::None => CappingStatusDto::None,
            CappingStatus::FirstWarning => CappingStatusDto::FirstWarning,
            CappingStatus::SecondWarning => CappingStatusDto::SecondWarning,
            CappingStatus::Capped => CappingStatusDto::Capped,
            CappingStatus::Unknown(status) => CappingStatusDto::Unknown { status },
        },
        total_quota,
        used_quota,
        cycle_start,
        cycle_end,
    }
}

fn failed_reason(reason: FailedReason) -> FailedReasonDto {
    let ban = reason.ban_duration();
    let FailedReason {
        event,
        reason,
        code,
        expire: _,
        message,
        // It can hold anything.
        raw: _,
    } = reason;
    FailedReasonDto {
        event: match event {
            FailedEvent::LoggedOut => FailedEventDto::LoggedOut,
            FailedEvent::TemporaryBan => FailedEventDto::TemporaryBan,
            FailedEvent::ClientOutdated => FailedEventDto::ClientOutdated,
            FailedEvent::StreamReplaced => FailedEventDto::StreamReplaced,
            FailedEvent::ConnectFailure => FailedEventDto::ConnectFailure,
            FailedEvent::CatRefreshError => FailedEventDto::CatRefreshError,
            FailedEvent::Unknown(event) => FailedEventDto::Unknown { event },
        },
        failure_code: reason,
        ban_code: code,
        ban_seconds: ban.and_then(|ban| i64::try_from(ban.as_secs()).ok()),
        message,
    }
}

// ---- Capabilities ----------------------------------------------------------------

/// The answer for one action.
pub(crate) fn capability((action, answer): (Action, Capability)) -> CapabilityDto {
    CapabilityDto {
        action: self::action(action),
        support: match answer {
            Capability::Yes => SupportDto::Yes,
            Capability::Unknown => SupportDto::Unknown,
            Capability::No(reason) => SupportDto::No {
                reason: match reason {
                    Reason::EngineUnsupported => UnsupportedReasonDto::Engine,
                    Reason::VersionTooOld { min } => UnsupportedReasonDto::VersionTooOld {
                        min: min.as_str().to_owned(),
                    },
                    Reason::TierLimit => UnsupportedReasonDto::Tier,
                    Reason::SessionConfig => UnsupportedReasonDto::SessionConfig,
                    Reason::LearnedUnsupported => UnsupportedReasonDto::Learned,
                    Reason::KeyScope => UnsupportedReasonDto::KeyScope,
                },
            },
        },
    }
}

fn action(action: Action) -> ActionDto {
    match action {
        Action::ChatsApi => ActionDto::ChatsApi,
        Action::Merge => ActionDto::Merge,
        Action::GapFillAllMessages => ActionDto::GapFillAllMessages,
        Action::PregeneratedMessageId => ActionDto::PregeneratedMessageId,
        Action::AckPresenceEvents => ActionDto::AckPresenceEvents,
        Action::ArchiveChat => ActionDto::ArchiveChat,
        Action::DeleteChat => ActionDto::DeleteChat,
        Action::ChatArchiveEvent => ActionDto::ChatArchiveEvent,
        Action::StarMessage => ActionDto::StarMessage,
        Action::PinMessage => ActionDto::PinMessage,
        Action::Forward => ActionDto::Forward,
        Action::ContactAbout => ActionDto::ContactAbout,
        Action::BlockContact => ActionDto::BlockContact,
        Action::LabelEvents => ActionDto::LabelEvents,
        Action::PasskeyPairing => ActionDto::PasskeyPairing,
        Action::ReachoutTimelock => ActionDto::ReachoutTimelock,
        Action::MessageCapping => ActionDto::MessageCapping,
        Action::GroupJoinRequests => ActionDto::GroupJoinRequests,
        Action::SendSticker => ActionDto::SendSticker,
        Action::MemberTags => ActionDto::MemberTags,
        Action::FollowMuteChannel => ActionDto::FollowMuteChannel,
        Action::CreateChannel => ActionDto::CreateChannel,
        Action::StatusAudience => ActionDto::StatusAudience,
        Action::EventMessages => ActionDto::EventMessages,
        Action::SessionScreenshot => ActionDto::SessionScreenshot,
        Action::ScopedApiKeys => ActionDto::ScopedApiKeys,
        Action::MultipleSessions => ActionDto::MultipleSessions,
        Action::SendMedia => ActionDto::SendMedia,
        Action::StartSession => ActionDto::StartSession,
        Action::StopSession => ActionDto::StopSession,
        Action::RestartSession => ActionDto::RestartSession,
        Action::LogoutSession => ActionDto::LogoutSession,
        Action::LogoutPurgeApps => ActionDto::LogoutPurgeApps,
        Action::DeleteSession => ActionDto::DeleteSession,
        Action::LifecycleRoutes => ActionDto::LifecycleRoutes,
        Action::DownloadMedia => ActionDto::DownloadMedia,
    }
}
