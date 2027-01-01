//! Search over the messages stored on this computer, in every session or
//! in one chat (spec M3-21; Plan §4.10). WAHA has no search: only what the
//! store has is found.
//!
//! [`SearchQuery`]'s text is normalized with the store's options, the ones
//! the index was built with, and each of its words finds the messages with
//! a word that starts with it, in the body or the sender's indexed name
//! (see [`switchloft_store::search`]). Hits come newest first, by `(ts,
//! ord, pk)`, a page at a time. The first page also counts them, up to
//! [`TOTAL_CAP`].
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

use std::collections::HashMap;
use std::ops::Range;

use switchloft_store::repo::messages::{self, MessageCursor};
use switchloft_store::repo::{MAX_PAGE_LIMIT, aliases, chats};
use switchloft_store::search::{
    self as store_search, NormalizeOptions, normalize_with_sources, query_terms,
};
use switchloft_store::{ReadConn, StoreError};
use unicode_normalization::UnicodeNormalization;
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
    /// Only messages from this sender: their exact id, or words that start
    /// the words of their indexed name.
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
    let max = u32::try_from(MAX_PAGE_LIMIT).unwrap_or(u32::MAX);
    let store_query = store_search::SearchQuery {
        text: query.text.clone(),
        server: None,
        sessions,
        chat: chat_id,
        sender: query.sender.clone(),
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

    let options = conn.search_options();
    let terms = term_words(&query.text, &options);
    let mut names = Names::new(conn, media);
    let mut chat_names: HashMap<(SessionKey, ChatId), String> = HashMap::new();
    let mut items = Vec::with_capacity(found.items.len());
    for hit in found.items {
        // Gone since the search read it: it is left out.
        let message = match messages::get_by_pk(conn, hit.pk) {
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

/// A word as FTS5's `unicode61` tokenizer, with `remove_diacritics 2`,
/// makes it of normalized text: its characters, and its folded form.
struct Word {
    /// The characters of the normalized text it is, by index.
    chars: Range<usize>,
    /// What the index holds for it.
    folded: String,
}

/// Whether the tokenizer counts `c` as part of a word: a letter, a digit or
/// a private-use character. A combining mark is none of them, though
/// Unicode calls some alphabetic: the tokenizer splits words at it (see
/// [`switchloft_store::search`]).
fn is_word_char(c: char) -> bool {
    (c.is_alphabetic() && !is_combining_mark(c))
        || c.is_numeric()
        || matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}')
}

/// Whether the tokenizer keeps `c` inside a word and drops it: the
/// combining accents it removes (SQLite's `sqlite3Fts5UnicodeIsdiacritic`).
fn is_diacritic(c: char) -> bool {
    const MASK0: u32 = 0x0802_9FDF;
    const MASK1: u32 = 0x0003_61F8;
    match u32::from(c) {
        code @ 768..=799 => MASK0 & (1 << (code - 768)) != 0,
        code @ 800..=817 => MASK1 & (1 << (code - 800)) != 0,
        _ => false,
    }
}

/// What the tokenizer folds a word's character into: a Latin letter with
/// accents into its base letter, as `remove_diacritics` does, anything else
/// into itself. The text is lowercase already.
fn fold_word_char(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    let mut decomposed = c.nfd();
    match (decomposed.next(), decomposed.next()) {
        (Some(base), Some(_)) if base.is_ascii_alphabetic() => base,
        _ => c,
    }
}

/// The words of normalized text, as the index has them.
fn words(normalized: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut current: Option<Word> = None;
    for (n, c) in normalized.chars().enumerate() {
        match current.as_mut() {
            Some(word) if is_word_char(c) || is_diacritic(c) => {
                word.chars.end = n + 1;
                if !is_diacritic(c) {
                    word.folded.push(fold_word_char(c));
                }
            }
            _ => {
                words.extend(current.take());
                if is_word_char(c) {
                    current = Some(Word {
                        chars: n..n + 1,
                        folded: fold_word_char(c).to_string(),
                    });
                }
            }
        }
    }
    words.extend(current);
    words
}

/// The terms of a query as the highlights look for them: each the folded
/// words the index finds in a row, the last of which as a prefix (spec
/// M3-21, D2). FTS5 reads a term with punctuation inside, such as
/// `555-12`, as such a run.
pub(crate) fn term_words(text: &str, options: &NormalizeOptions) -> Vec<Vec<String>> {
    query_terms(text, options)
        .iter()
        .map(|term| words(term).into_iter().map(|word| word.folded).collect())
        .filter(|term: &Vec<String>| !term.is_empty())
        .collect()
}

/// Where each term matches `body`: byte ranges of the original text, from
/// the first matched word's start to the last one's end and the marks and
/// tatweel right after it, sorted and apart.
fn matches(body: &str, terms: &[Vec<String>], options: &NormalizeOptions) -> Vec<Range<usize>> {
    let normalized = normalize_with_sources(body, options);
    let words = words(&normalized.text);
    let mut found: Vec<Range<usize>> = Vec::new();
    for term in terms {
        let Some((last, whole)) = term.split_last() else {
            continue;
        };
        for at in words.windows(term.len()) {
            let Some((last_word, whole_words)) = at.split_last() else {
                continue;
            };
            let same = whole_words
                .iter()
                .zip(whole)
                .all(|(word, term)| word.folded == *term);
            if !same || !last_word.folded.starts_with(last.as_str()) {
                continue;
            }
            let first_char = at.first().map_or(0, |word| word.chars.start);
            let (Some(first), Some(last)) = (
                normalized.sources.get(first_char),
                normalized
                    .sources
                    .get(last_word.chars.end.saturating_sub(1)),
            ) else {
                continue;
            };
            let mut end = last.end;
            // The marks on its last letter are the word's, those the
            // normalization dropped too.
            while let Some(c) = body.get(end..).and_then(|rest| rest.chars().next()) {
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
        while let Some(c) = body[start..end].chars().next() {
            if !joins_previous(c) || start >= anchor {
                break;
            }
            start += c.len_utf8();
        }
        let mut kept = body[start..end].char_indices().map(|(at, _)| start + at);
        let mut cut = kept.nth(SNIPPET_CHARS).unwrap_or(end);
        while let Some(c) = body[cut..end].chars().next() {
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
