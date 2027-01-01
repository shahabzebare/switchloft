//! Search over the messages stored on this computer, in every session or
//! in one chat (spec M3-21; Plan §4.10). WAHA has no search: only what the
//! store has is found.
//!
//! [`SearchQuery`]'s text is normalized with the store's options, the ones
//! the index was built with, and each of its words finds the messages with
//! a word that starts with it, in the body or the sender's indexed name, of
//! which ingest indexes none yet (#256; see [`switchloft_store::search`]).
//! Every word is a prefix (the lead's decision on #84). Status updates and
//! channels are left out, as the inbox never lists them. Hits come newest
//! first, by `(ts, ord, pk)`, a page at a time. The first page also counts
//! them, up to [`TOTAL_CAP`].
//!
//! **The sender filter** finds people by what the app shows for them (R5;
//! review H1, H2): their id or phone number, or words of their name (a
//! direct chat's name, or the account's own name for its own messages),
//! each person by all their ids, `@lid` and `@c.us`. Ingest indexes no
//! sender names (#256), so the names come from the chats and the sessions,
//! and the index's sender names are not asked for.
//!
//! **Snippets** show what the sender wrote, never the normalized text the
//! index holds (R4): up to [`SNIPPET_WORDS`] words of the body around the
//! first match, with `…` where the body was cut and each run of white space
//! as one space. Each word the query matched is highlighted, found in the
//! normalized body as the index finds it and mapped back to the characters
//! it came from ([`normalize_with_sources`]), marks and tatweel included.
//! The highlights are UTF-16 code-unit offsets into the snippet, so Dart
//! can cut the string with them. A hit that matched by its sender's name
//! only shows the start of its body, with nothing highlighted.
//!
//! Each page is read in one call on the store's read pool (R8).
//!
//! **Privacy:** queries, hits and snippets are message text, names and
//! phone numbers. Nothing of it is logged.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use switchloft_store::repo::messages::{self, MessageCursor};
use switchloft_store::repo::sessions as sessions_repo;
use switchloft_store::repo::{MAX_PAGE_LIMIT, SessionScope, aliases, chats};
use switchloft_store::search::{
    self as store_search, NormalizeOptions, SenderFilter, find_term, index_words,
    normalize_for_search, normalize_with_sources, query_terms,
};
use switchloft_store::{ReadConn, StoreError};
use unicode_normalization::char::is_combining_mark;
use waha_types::{ChatId, SessionKey};

use crate::events::ChatRef;
use crate::inbox::{MessageRef, Names, display_name};
use crate::media::MediaLookup;

/// The most hits the first page counts: [`SearchPage::total`] is at most
/// this, which means this many or more.
pub const TOTAL_CAP: u32 = 1_000;

/// How many words of the body a snippet shows, at most.
pub const SNIPPET_WORDS: usize = 12;

/// How many of a snippet's words come before the first match, at most.
const WORDS_BEFORE: usize = 3;

/// The most characters of the body a snippet shows, for a body with few
/// spaces, such as a long link.
const SNIPPET_CHARS: usize = 160;

/// How many characters before the first match a snippet cut by
/// [`SNIPPET_CHARS`] keeps.
const CHARS_BEFORE: usize = 40;

/// The most marks (and joiners) a cut or a highlight takes along with the
/// character they are on: more are cut (review 2, L4).
const MAX_JOINED: usize = 32;

/// What to search for, and where (R1).
///
/// **Privacy:** the text and the sender are what the user typed. Never log
/// them at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// The words to find. Text with no letter or digit finds nothing; FTS5's
    /// syntax in it is text, never an error (R2).
    pub text: String,
    /// Only these sessions' messages; every session's when empty.
    pub sessions: Vec<SessionKey>,
    /// Only this chat's messages: for the search in a thread. It is read
    /// by the id the store keeps it under. With `sessions` set, the chat's
    /// session must be one of them, or nothing is found.
    pub chat: Option<ChatRef>,
    /// Only messages from this sender: a person's WhatsApp id or phone
    /// number, or words that start the words of their name as the app shows
    /// it (a direct chat's name; the account's own name for its own
    /// messages), each person by all their ids. Empty is no filter.
    pub sender: Option<String>,
    /// Only messages sent at or after this time, in Unix seconds.
    pub from_ts: Option<i64>,
    /// Only messages sent at or before this time, in Unix seconds.
    pub to_ts: Option<i64>,
    /// Where the last page ended; the first page without one.
    pub cursor: Option<MessageCursor>,
    /// How many hits, from 1 to 500: more is capped, 0 is 1.
    pub limit: u32,
}

/// One page of hits (R3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    /// The hits, newest first.
    pub items: Vec<SearchHit>,
    /// Where the next page starts: `None` when this is the last.
    pub next: Option<MessageCursor>,
    /// How many hits there are in all, counted up to [`TOTAL_CAP`], which
    /// means that many or more. On the first page only (no cursor).
    pub total: Option<u32>,
}

/// A message that matched (R4).
///
/// **Privacy:** it holds message text, names and phone numbers. Never log
/// its `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// The message: jump to it with `messages_around`.
    pub msg: MessageRef,
    /// Its chat, by the id the store keeps it under.
    pub chat: ChatRef,
    /// The chat's name, as the inbox shows it.
    pub chat_name: String,
    /// The session's name.
    pub session_name: String,
    /// The session's color: an index into the six session colors.
    pub session_color: Option<u8>,
    /// Who sent it, as the thread names them: the account for its own.
    /// `None` when that isn't known.
    pub sender_name: Option<String>,
    /// When it was sent, in Unix seconds.
    pub ts: i64,
    /// Its text around the first match.
    pub snippet: Snippet,
}

/// Part of a message's text, with the words that matched (R4).
///
/// **Privacy:** it is message text. Never log it at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snippet {
    /// The text: see the module docs.
    pub text: String,
    /// The matched words in `text`, in order, apart from each other.
    pub highlights: Vec<Highlight>,
}

/// Where a matched word is in a [`Snippet`]: UTF-16 code units from the
/// start of its text, `start` included and `end` not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Highlight {
    /// The first code unit.
    pub start: u32,
    /// Past the last code unit.
    pub end: u32,
}

/// One page of search results for `query`, read through `conn`. `media`
/// is what the names of the people are read with, as the inbox reads them.
pub(crate) fn page(
    conn: &ReadConn<'_>,
    media: &MediaLookup,
    query: &SearchQuery,
) -> Result<SearchPage, StoreError> {
    let first = query.cursor.is_none();
    let (sessions, chat_id) = match &query.chat {
        Some(chat) => {
            if !query.sessions.is_empty() && !query.sessions.contains(&chat.session) {
                return Ok(SearchPage {
                    total: first.then_some(0),
                    ..SearchPage::default()
                });
            }
            // By the id the store keeps the chat under.
            let chat_id = aliases::canonical(conn, &chat.session, &chat.chat_id)?;
            (vec![chat.session.clone()], Some(chat_id))
        }
        None => (query.sessions.clone(), None),
    };
    let options = conn.search_options();
    // A text without a term finds nothing: no sender is looked up for it.
    if query_terms(&query.text, &options).is_empty() {
        return Ok(SearchPage {
            total: first.then_some(0),
            ..SearchPage::default()
        });
    }
    // An empty sender is no filter, not a filter that keeps nothing.
    let sender = query
        .sender
        .as_deref()
        .map(str::trim)
        .filter(|sender| !sender.is_empty())
        .map(|sender| {
            // No sessions is a search of all of them.
            let scope = if sessions.is_empty() {
                SessionScope::All
            } else {
                SessionScope::Sessions(&sessions)
            };
            senders(conn, sender, scope, &options)
        })
        .transpose()?;
    let max = u32::try_from(MAX_PAGE_LIMIT).unwrap_or(u32::MAX);
    let store_query = store_search::SearchQuery {
        text: query.text.clone(),
        server: None,
        sessions,
        chat: chat_id,
        sender,
        from_ts: query.from_ts,
        to_ts: query.to_ts,
        limit: usize::try_from(query.limit.clamp(1, max)).unwrap_or(1),
        cursor: query.cursor,
    };
    let found = store_search::search(conn, &store_query)?;
    let total = if first {
        let cap = usize::try_from(TOTAL_CAP).unwrap_or(usize::MAX);
        let counted = store_search::count(conn, &store_query, cap)?;
        Some(u32::try_from(counted).unwrap_or(TOTAL_CAP))
    } else {
        None
    };

    let terms = term_words(&query.text, &options);
    let mut names = Names::new(conn, media);
    let mut chat_names: HashMap<(SessionKey, ChatId), String> = HashMap::new();
    let mut items = Vec::with_capacity(found.items.len());
    for hit in found.items {
        // Gone or revoked since the search read it: it is left out (R3).
        let message = match messages::get_by_pk(conn, hit.pk) {
            Ok(row) if row.message.revoked => continue,
            Ok(row) => row.message,
            Err(StoreError::NotFound) => continue,
            Err(error) => return Err(error),
        };
        let key = (hit.session.clone(), hit.chat_id.clone());
        let chat_name = match chat_names.get(&key) {
            Some(name) => name.clone(),
            None => {
                let stored = chats::get(conn, &hit.session, &hit.chat_id)?;
                let name = display_name(
                    &hit.chat_id,
                    stored.and_then(|row| row.chat.name).as_deref(),
                );
                chat_names.insert(key, name.clone());
                name
            }
        };
        let sender_name = if message.id.from_me() {
            names.me(&hit.session)?.map(|me| me.display_name)
        } else {
            message
                .sender_id
                .as_ref()
                .map(|sender| names.person(&hit.session, sender))
                .transpose()?
                .map(|person| person.display_name)
        };
        let session_color = names.session_color(&hit.session)?;
        let snippet = snippet(message.body.as_deref().unwrap_or(""), &terms, &options);
        items.push(SearchHit {
            session_name: hit.session.name.clone(),
            msg: MessageRef {
                session: hit.session.clone(),
                id: message.id,
            },
            chat: ChatRef {
                session: hit.session,
                chat_id: hit.chat_id,
            },
            chat_name,
            session_color,
            sender_name,
            ts: hit.ts,
            snippet,
        });
    }
    Ok(SearchPage {
        items,
        next: found.next,
        total,
    })
}

/// The terms of a query as the highlights look for them: each the folded
/// words the index finds in a row, the last of which as a prefix (spec
/// M3-21, D2). See [`store_search::term_words`].
pub(crate) fn term_words(text: &str, options: &NormalizeOptions) -> Vec<Vec<String>> {
    store_search::term_words(text, options)
}

/// Where each term matches `body`: byte ranges of the original text, from
/// the first matched word's start to the last one's end and the marks and
/// tatweel right after it, sorted and apart. The words are the index's
/// ([`index_words`]), found in the normalized body and mapped back through
/// [`normalize_with_sources`].
fn matches(body: &str, terms: &[Vec<String>], options: &NormalizeOptions) -> Vec<Range<usize>> {
    let normalized = normalize_with_sources(body, options);
    let words = index_words(&normalized.text);
    let mut found: Vec<Range<usize>> = Vec::new();
    for term in terms {
        for at in find_term(&words, term) {
            let (Some(first_word), Some(last_word)) =
                (words.get(at.start), words.get(at.end.saturating_sub(1)))
            else {
                continue;
            };
            let (Some(first), Some(last)) = (
                normalized.sources.get(first_word.chars.start),
                normalized
                    .sources
                    .get(last_word.chars.end.saturating_sub(1)),
            ) else {
                continue;
            };
            let mut end = last.end;
            // The marks on its last letter are the word's, those the
            // normalization dropped too; a few of them.
            let after = body.get(end..).unwrap_or_default().chars();
            for c in after.take(MAX_JOINED) {
                if !is_combining_mark(c) && c != '\u{0640}' {
                    break;
                }
                end += c.len_utf8();
            }
            found.push(first.start..end);
        }
    }
    found.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(found.len());
    for range in found {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// Whether every term of `terms` is in `name`, as the index finds a term in
/// a text: each a run of words that start with its words.
fn name_has(name: &str, terms: &[Vec<String>], options: &NormalizeOptions) -> bool {
    let words = index_words(&normalize_for_search(name, options));
    terms.iter().all(|term| !find_term(&words, term).is_empty())
}

/// A phone number as typed: digits, with spaces, dashes, dots or brackets
/// between them and a `+` before them, as the app shows a person without a
/// name (`+15550001111`). At least 5 digits.
fn phone_number(text: &str) -> Option<String> {
    let text = text.strip_prefix('+').unwrap_or(text);
    let mut digits = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '0'..='9' => digits.push(c),
            ' ' | '-' | '.' | '(' | ')' => {}
            _ => return None,
        }
    }
    (digits.len() >= 5).then_some(digits)
}

/// Whom the sender filter `text` names (R1, R5; review H1, H2), in
/// `scope`:
///
/// - a WhatsApp id as typed (`…@c.us`, `…@lid`, `…@s.whatsapp.net`), or
///   the number the app shows for a person without a name: `+digits` for a
///   `@c.us` id, bare digits for a `@lid` (bare digits are tried as both);
/// - the people whose name, as the app shows it, has a word starting with
///   each word of the text, normalized: a direct chat's stored name;
/// - the account, by its own name: its own messages, of a session that
///   still has its row, where the name is kept.
///
/// Each person's every id goes in, `@lid` and `@c.us` alike, in the
/// sessions the search covers. The sender names the index can hold are not
/// asked for: ingest indexes none yet (#256).
fn senders(
    conn: &ReadConn<'_>,
    text: &str,
    scope: SessionScope<'_>,
    options: &NormalizeOptions,
) -> Result<SenderFilter, StoreError> {
    let mut ids = HashSet::new();
    if let Ok(id) = ChatId::parse(text) {
        ids.insert(id);
    } else if let Some(number) = phone_number(text) {
        // The app shows a `@c.us` id as `+digits` and an unnamed `@lid` as
        // its bare digits (inbox::display_name): bare digits are either.
        let suffixes: &[&str] = if text.starts_with('+') {
            &["c.us"]
        } else {
            &["c.us", "lid"]
        };
        for suffix in suffixes {
            if let Ok(id) = ChatId::parse(&format!("{number}@{suffix}")) {
                ids.insert(id);
            }
        }
    }
    let terms = term_words(text, options);
    let mut own_in = Vec::new();
    if !terms.is_empty() {
        for (_, id, name) in chats::named_people(conn, scope)? {
            if name_has(&name, &terms, options) {
                ids.insert(id);
            }
        }
        for (session, name) in sessions_repo::named_accounts(conn, scope)? {
            if name_has(&name, &terms, options) {
                own_in.push(session);
            }
        }
    }
    // The aliases are per session: those the search covers, every one
    // with aliases stored for a search of all (review 3, H1).
    let ids: Vec<ChatId> = ids.into_iter().collect();
    Ok(SenderFilter {
        ids: aliases::linked(conn, scope, &ids)?,
        // Ingest indexes no sender names yet (#256): asking the index for
        // them would merge its doclists for nothing.
        name: String::new(),
        own_in,
    })
}

/// Whether a cut before `c` would split it from what comes before it: a
/// mark, a zero-width joiner or a variation selector.
fn joins_previous(c: char) -> bool {
    is_combining_mark(c) || matches!(c, '\u{200D}' | '\u{FE00}'..='\u{FE0F}')
}

/// A snippet of `body` with each match of `terms` highlighted: see the
/// module docs.
pub(crate) fn snippet(body: &str, terms: &[Vec<String>], options: &NormalizeOptions) -> Snippet {
    let found = matches(body, terms, options);
    // The body's words: its runs of anything but white space.
    let mut spans: Vec<Range<usize>> = Vec::new();
    for (at, c) in body.char_indices() {
        let end = at + c.len_utf8();
        match spans.last_mut() {
            _ if c.is_whitespace() => {}
            Some(span) if span.end == at => span.end = end,
            _ => spans.push(at..end),
        }
    }
    if spans.is_empty() {
        return Snippet::default();
    }

    // The window of words: a few before the first match, up to
    // SNIPPET_WORDS in all.
    let count = spans.len();
    let at = found
        .first()
        .and_then(|first| spans.iter().position(|span| span.end > first.start))
        .unwrap_or(0);
    let mut from = at.saturating_sub(WORDS_BEFORE);
    let to = (from + SNIPPET_WORDS).min(count);
    from = from.min(to.saturating_sub(SNIPPET_WORDS));
    let mut start = spans[from].start;
    let mut end = spans[to - 1].end;

    // A window of few spaces, such as a long link, is cut to characters
    // around the first match.
    if body[start..end].chars().count() > SNIPPET_CHARS {
        let anchor = found
            .first()
            .map_or(start, |first| first.start.clamp(start, end));
        let before: Vec<(usize, char)> = body[start..anchor].char_indices().collect();
        let back = before.len().saturating_sub(CHARS_BEFORE);
        start += before.get(back).map_or(anchor - start, |(at, _)| *at);
        for c in body[start..end].chars().take(MAX_JOINED) {
            if !joins_previous(c) || start >= anchor {
                break;
            }
            start += c.len_utf8();
        }
        let mut kept = body[start..end].char_indices().map(|(at, _)| start + at);
        let mut cut = kept.nth(SNIPPET_CHARS).unwrap_or(end);
        for c in body[cut..end].chars().take(MAX_JOINED) {
            if !joins_previous(c) {
                break;
            }
            cut += c.len_utf8();
        }
        end = cut;
        let trimmed = body[start..end].trim();
        let lead = body[start..end].len() - body[start..end].trim_start().len();
        start += lead;
        end = start + trimmed.len();
    }
    let cut_before = from > 0 || start > spans[from].start;
    let cut_after = to < count || end < spans[to - 1].end;

    // The text, each white space run one space, and where each highlight
    // goes in it, in UTF-16 code units.
    let mut text = String::with_capacity(end - start + 8);
    let mut units: u32 = 0;
    if cut_before {
        text.push('…');
        units += 1;
    }
    let mut at_unit: Vec<(usize, u32)> = Vec::with_capacity(end - start + 1);
    let mut in_space = false;
    for (offset, c) in body[start..end].char_indices() {
        at_unit.push((start + offset, units));
        if c.is_whitespace() {
            if !in_space {
                text.push(' ');
                units += 1;
            }
            in_space = true;
        } else {
            text.push(c);
            units += u32::try_from(c.len_utf16()).unwrap_or(2);
            in_space = false;
        }
    }
    at_unit.push((end, units));
    let unit_of = |byte: usize| {
        let at = at_unit.partition_point(|(b, _)| *b < byte);
        at_unit.get(at).map_or(units, |(_, unit)| *unit)
    };
    let highlights = found
        .iter()
        .filter(|range| range.end > start && range.start < end)
        .map(|range| Highlight {
            start: unit_of(range.start.max(start)),
            end: unit_of(range.end.min(end)),
        })
        .filter(|highlight| highlight.start < highlight.end)
        .collect();
    if cut_after {
        text.push('…');
    }
    Snippet { text, highlights }
}
