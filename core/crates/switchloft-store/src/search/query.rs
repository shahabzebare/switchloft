//! Searching the index (spec R5, R6, R7).

use rusqlite::Row;
use waha_types::{ChatId, ServerId, SessionKey};

use crate::repo::accounts::of_a_current_account;
use crate::repo::messages::{MessageCursor, MessagePk};
use crate::repo::{Page, corrupt, fetch_limit, into_page, page_limit};
use crate::search::NormalizeOptions;
use crate::search::normalize::normalize_for_search;
use crate::search::words::index_words;
use crate::{ReadConn, StoreError};

/// Marks where a matched word starts in [`SearchHit::snippet`].
pub const SNIPPET_START: char = '\u{2}';
/// Marks where a matched word ends in [`SearchHit::snippet`].
pub const SNIPPET_END: char = '\u{3}';
/// The most query terms a search uses. Later terms are ignored, so a long
/// pasted text can't tie up a read connection.
pub const MAX_QUERY_TERMS: usize = 32;
/// The most characters of the query text a search reads. Later words are
/// ignored, as words past [`MAX_QUERY_TERMS`] are, and a word that runs
/// past the end is cut there and searched as a prefix, so a huge paste is
/// never normalized in full.
pub const MAX_QUERY_CHARS: usize = 1024;
/// The words FTS5 reads as operators, and only in capitals. [`search`]
/// drops a query word that is exactly one of them, as query syntax (AC6);
/// any other spelling (`and`, `And`, `"AND"`) is a word. `NEAR` is not one:
/// FTS5 reads it as syntax only in `NEAR(…)`, and a bare `NEAR` as the word
/// "near", so `search` searches it as a word too.
const FTS5_OPERATORS: [&str; 3] = ["AND", "OR", "NOT"];

/// A search: the text, optional filters, and a page.
///
/// Every filter that is set must hold. `server` and `sessions` overlap (a
/// session belongs to a server), so a pair that disagrees, such as server 2
/// with a session on server 1, gives an empty page rather than an error.
///
/// **Privacy:** the text and the sender are what the user typed. Never log
/// them at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    /// What to find. Each word finds messages with a word that starts with
    /// it, and a message must match every word. A word that is exactly
    /// `AND`, `OR` or `NOT` is FTS5 syntax and ignored, like `"`, `*` and
    /// `(`; any other spelling of them, and `NEAR`, is a word.
    pub text: String,
    /// Only messages cached for this server. Needless with `sessions`,
    /// which name their servers.
    pub server: Option<ServerId>,
    /// Only messages in these sessions (each on its own server); every
    /// session's when empty (spec M3-21, R1).
    pub sessions: Vec<SessionKey>,
    /// Only messages in this chat (in any session, unless `sessions` is
    /// set).
    pub chat: Option<ChatId>,
    /// Only messages from these senders (spec M3-21, R1).
    pub sender: Option<SenderFilter>,
    /// Only messages sent at or after this time, in Unix seconds.
    pub from_ts: Option<i64>,
    /// Only messages sent at or before this time, in Unix seconds.
    pub to_ts: Option<i64>,
    /// The page size, capped at [`MAX_PAGE_LIMIT`](crate::repo::MAX_PAGE_LIMIT).
    /// 0 gives an empty page.
    pub limit: usize,
    /// Where to continue: the previous page's `next`.
    pub cursor: Option<MessageCursor>,
}

impl SearchQuery {
    /// A search for `text` everywhere, first page.
    pub fn new(text: impl Into<String>, limit: usize) -> Self {
        Self {
            text: text.into(),
            server: None,
            sessions: Vec::new(),
            chat: None,
            sender: None,
            from_ts: None,
            to_ts: None,
            limit,
            cursor: None,
        }
    }
}

/// Who a search's messages are from (spec M3-21, R1): a message matches
/// when any of the three holds. One that is empty holds for none.
///
/// **Privacy:** it holds phone numbers and what the user typed. Never log
/// it at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SenderFilter {
    /// Its `sender_id` is one of these, as stored. Pass each person's every
    /// id, `@lid` and `@c.us` ([`aliases::linked`]): a message stored
    /// before its sender's alias was known keeps the `@lid`.
    ///
    /// [`aliases::linked`]: crate::repo::aliases::linked
    pub ids: Vec<ChatId>,
    /// Its indexed sender name has a word starting with each word of this
    /// text, normalized as the index is (the FTS5 index's `sender_norm`
    /// column). Only names passed to
    /// [`index_message`](crate::search::index_message) are indexed.
    pub name: String,
    /// It is the account's own, in one of these sessions.
    pub own_in: Vec<SessionKey>,
}

/// A message that matched.
///
/// **Privacy:** the snippet is message text. Never log it at `info` or
/// above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// The message's row id.
    pub pk: MessagePk,
    /// The message's session.
    pub session: SessionKey,
    /// The chat it is filed under.
    pub chat_id: ChatId,
    /// When it was sent, in Unix seconds.
    pub ts: i64,
    /// Where it sorts among its chat's messages of its second: see
    /// [`StoredMessage::ord`](crate::repo::messages::StoredMessage::ord).
    pub ord: i64,
    /// Up to 12 words of the normalized body (or sender name) around the
    /// match, with each matched word between [`SNIPPET_START`] and
    /// [`SNIPPET_END`], and `…` where text was cut.
    pub snippet: String,
}

impl SearchHit {
    /// The cursor just past this hit.
    pub fn cursor(&self) -> MessageCursor {
        MessageCursor {
            ts: self.ts,
            ord: self.ord,
            pk: self.pk,
        }
    }
}

/// The conditions a match must meet, shared by [`SEARCH`] and [`COUNT`].
/// `?1` is the FTS5 expression; `?2` to `?9` the filters, NULL when unset:
/// the server; the sessions, as a JSON array of `[server, name]` pairs; the
/// chat; the sender's ids as a JSON array (NULL without a sender filter),
/// the FTS5 expression on the sender name (NULL without a term) and the
/// sessions of the account's own messages, as pairs; the first and the last
/// time.
/// Revoked messages are left out, and so is what is kept apart of an
/// earlier account.
///
/// Status updates and channels are left out, as the inbox never lists them
/// (spec M3-08, R2; `chats::listed_in_inbox`, whose rule this is by the
/// stored chat id's text: `status@broadcast` and `…@newsletter`; a test
/// holds the two together).
///
/// The FTS5 rowid is the message's pk: each match reads its message by its
/// primary key, and every filter is checked on that row. The sessions and
/// the sender name are each read once, into an ephemeral index, as they
/// don't depend on the row.
macro_rules! search_conditions {
    () => {
        concat!(
            "messages_fts MATCH ?1 AND m.revoked = 0 \
             AND m.chat_id <> 'status@broadcast' AND m.chat_id NOT GLOB '*@newsletter' AND ",
            of_a_current_account!("m.session"),
            " AND (?2 IS NULL OR m.server_id = ?2) \
             AND (?3 IS NULL OR (m.server_id, m.session) IN \
             (SELECT s.value ->> 0, s.value ->> 1 FROM json_each(?3) AS s)) \
             AND (?4 IS NULL OR m.chat_id = ?4) \
             AND (?5 IS NULL OR m.sender_id IN (SELECT i.value FROM json_each(?5) AS i) \
             OR (?6 IS NOT NULL AND m.pk IN \
             (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?6)) \
             OR (m.from_me = 1 AND (m.server_id, m.session) IN \
             (SELECT o.value ->> 0, o.value ->> 1 FROM json_each(?7) AS o))) \
             AND (?8 IS NULL OR m.ts >= ?8) \
             AND (?9 IS NULL OR m.ts <= ?9)"
        )
    };
}

/// One search page: the [`search_conditions`], then `?10` to `?12` the
/// cursor and `?13` the fetch limit.
///
/// It runs in two steps, so only the page's rows pay for a snippet.
/// `page` finds the page's rows, with no snippet: SQLite computes every
/// result column of every match before sorting them, and `snippet()` reads
/// and tokenizes the message again. Then the same MATCH, joined to `page`
/// (`CROSS JOIN` keeps the MATCH as the outer loop, so it runs once), gives
/// the snippets for those rows only. Both steps run in one statement, so
/// they see the same rows. Every match is still read and sorted by
/// `(ts, ord, pk)`, which no index can give: the order of a chat's
/// messages (spec M3-06e), so a chat's hits come in its thread's order.
pub(crate) const SEARCH: &str = concat!(
    "WITH page AS MATERIALIZED (\
     SELECT m.pk, m.server_id, m.session, m.chat_id, m.ts, m.ord \
     FROM messages_fts JOIN messages AS m ON m.pk = messages_fts.rowid \
     WHERE ",
    search_conditions!(),
    " AND (?10 IS NULL OR (m.ts, m.ord, m.pk) < (?10, ?11, ?12)) \
     ORDER BY m.ts DESC, m.ord DESC, m.pk DESC LIMIT ?13) \
     SELECT page.pk, page.server_id, page.session, page.chat_id, page.ts, page.ord, \
     snippet(messages_fts, -1, char(2), char(3), '…', 12) \
     FROM messages_fts CROSS JOIN page ON page.pk = messages_fts.rowid \
     WHERE messages_fts MATCH ?1 \
     ORDER BY page.ts DESC, page.ord DESC, page.pk DESC"
);

/// How many messages match, up to `?10`: the [`search_conditions`], with
/// no order, stopping at the cap.
pub(crate) const COUNT: &str = concat!(
    "SELECT count(*) FROM (SELECT 1 \
     FROM messages_fts JOIN messages AS m ON m.pk = messages_fts.rowid \
     WHERE ",
    search_conditions!(),
    " LIMIT ?10)"
);

/// The words of the query's first [`MAX_QUERY_CHARS`] characters, without
/// those that are exactly one of FTS5's operator words, which are query
/// syntax (AC6). Words are split where [`match_expression`] splits terms,
/// at whitespace and control characters.
fn query_words(text: &str) -> String {
    let head = match text.char_indices().nth(MAX_QUERY_CHARS) {
        Some((end, _)) => text.get(..end).unwrap_or(text),
        None => text,
    };
    head.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty() && !FTS5_OPERATORS.contains(word))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The FTS5 expression for normalized query text, or `None` when no term
/// is left.
///
/// Terms are split at whitespace and control characters. A term the index
/// makes no word of ([`index_words`], SQLite's tokenizer) is dropped, and so
/// is a repeated one; the first [`MAX_QUERY_TERMS`] are kept. Each term is
/// quoted, with any `"` inside doubled, and followed by `*`, so it matches
/// words that start with it and FTS5's syntax (`AND`, `OR`, `NOT`, `NEAR(`,
/// `*`, `^`, `:`, parentheses) is only ever text. FTS5 ANDs the terms.
pub(crate) fn match_expression(normalized: &str) -> Option<String> {
    expression(normalized, "")
}

/// The FTS5 expression for normalized sender text: each term as in
/// [`match_expression`], in the `sender_norm` column only. `None` when no
/// term is left.
fn sender_expression(normalized: &str) -> Option<String> {
    expression(normalized, "sender_norm : ")
}

/// The terms of normalized text, as [`match_expression`] keeps them.
fn terms(normalized: &str) -> Vec<&str> {
    let mut terms: Vec<&str> = Vec::new();
    for term in normalized.split(|c: char| c.is_whitespace() || c.is_control()) {
        if terms.len() == MAX_QUERY_TERMS {
            break;
        }
        // A term the index makes no word of finds nothing, and FTS5 would
        // read it as an empty phrase.
        if !index_words(term).is_empty() && !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms
}

/// Each term quoted, as a prefix, after `column`, ANDed.
fn expression(normalized: &str, column: &str) -> Option<String> {
    let terms = terms(normalized);
    if terms.is_empty() {
        return None;
    }
    let quoted: Vec<String> = terms
        .iter()
        .map(|term| format!("{column}\"{}\"*", term.replace('"', "\"\"")))
        .collect();
    Some(quoted.join(" "))
}

/// The terms [`search`] looks for in `text`, normalized with `options`, in
/// the order it has them: the words of its first [`MAX_QUERY_CHARS`]
/// characters, without FTS5's operator words, repeats and words the index
/// makes no word of, at most [`MAX_QUERY_TERMS`]. A message matches when it
/// has a word that starts with each, in its body or its sender name (spec
/// M3-21, D2: for the highlights of a hit). FTS5's tokenizer splits a term
/// with punctuation inside into words it matches in a row.
pub fn query_terms(text: &str, options: &NormalizeOptions) -> Vec<String> {
    let normalized = normalize_for_search(&query_words(text), options);
    terms(&normalized).into_iter().map(str::to_owned).collect()
}

/// Finds the messages with a word starting with each word of the query,
/// newest first (spec R5). The text is normalized with the store's
/// options, as indexed text was. Pass the previous page's `next` as the
/// query's `cursor` to continue; the cursor's message itself is never
/// repeated.
///
/// Revoked messages ("deleted for everyone") are never found, though their
/// search rows are kept. Neither are the messages of an account its session
/// had before ([`accounts`](crate::repo::accounts)).
///
/// Only the first [`MAX_QUERY_CHARS`] characters of the text are read.
///
/// A query the index makes no word of after normalization (only
/// punctuation, marks or FTS5 syntax) gives an empty page, never an error
/// (R7). So does
/// a query of only FTS5's operator words in capitals (`AND`, `OR`, `NOT`):
/// a word that is exactly one of them is dropped as syntax (AC6). A bare
/// `NEAR` is a word, as FTS5 reads it.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a matching row doesn't decode, or any
/// SQLite error.
pub fn search(
    conn: &ReadConn<'_>,
    query: &SearchQuery,
) -> Result<Page<SearchHit, MessageCursor>, StoreError> {
    let empty = || Page {
        items: Vec::new(),
        next: None,
    };
    let limit = page_limit(query.limit);
    if limit == 0 {
        return Ok(empty());
    }
    let Some(filters) = Filters::of(conn, query) else {
        return Ok(empty());
    };
    let raw = conn
        .inner
        .prepare_cached(SEARCH)?
        .query_map(
            rusqlite::params![
                filters.expression,
                filters.server,
                filters.sessions,
                filters.chat,
                filters.sender_ids,
                filters.sender_name,
                filters.own_in,
                query.from_ts,
                query.to_ts,
                query.cursor.map(|cursor| cursor.ts),
                query.cursor.map(|cursor| cursor.ord),
                query.cursor.map(|cursor| cursor.pk.get()),
                fetch_limit(limit),
            ],
            RawHit::from_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let hits = raw
        .into_iter()
        .map(RawHit::decode)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(into_page(hits, limit, SearchHit::cursor))
}

/// How many messages `query` finds, counting up to `cap`: `cap` means
/// `cap` or more (spec M3-21, design notes: the in-chat counter). Its
/// cursor and limit don't count.
///
/// # Errors
///
/// Any SQLite error.
pub fn count(conn: &ReadConn<'_>, query: &SearchQuery, cap: usize) -> Result<usize, StoreError> {
    if cap == 0 {
        return Ok(0);
    }
    let Some(filters) = Filters::of(conn, query) else {
        return Ok(0);
    };
    let counted: i64 = conn.inner.prepare_cached(COUNT)?.query_row(
        rusqlite::params![
            filters.expression,
            filters.server,
            filters.sessions,
            filters.chat,
            filters.sender_ids,
            filters.sender_name,
            filters.own_in,
            query.from_ts,
            query.to_ts,
            i64::try_from(cap).unwrap_or(i64::MAX),
        ],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(counted).unwrap_or(0))
}

/// A query's parameters for [`search_conditions`], as SQLite takes them.
struct Filters {
    expression: String,
    server: Option<String>,
    /// The sessions as a JSON array of `[server, name]` pairs; `None` for
    /// every session.
    sessions: Option<String>,
    chat: Option<String>,
    /// The sender filter's ids, as a JSON array; `None` without a filter.
    sender_ids: Option<String>,
    /// The sender filter's FTS5 expression on the sender name.
    sender_name: Option<String>,
    /// The sessions of the account's own messages the sender filter keeps,
    /// as pairs.
    own_in: Option<String>,
}

/// Sessions as a JSON array of `[server, name]` pairs.
fn session_pairs(sessions: &[SessionKey]) -> String {
    let pairs: Vec<[String; 2]> = sessions
        .iter()
        .map(|key| [key.server.to_string(), key.name.clone()])
        .collect();
    serde_json::Value::from(pairs).to_string()
}

impl Filters {
    /// The parameters of `query`, or `None` when its text has no term: it
    /// finds nothing.
    fn of(conn: &ReadConn<'_>, query: &SearchQuery) -> Option<Self> {
        let normalized = normalize_for_search(&query_words(&query.text), &conn.search);
        let expression = match_expression(&normalized)?;
        let sessions = (!query.sessions.is_empty()).then(|| session_pairs(&query.sessions));
        let sender = query.sender.as_ref();
        let sender_ids = sender.map(|sender| {
            let ids: Vec<String> = sender.ids.iter().map(ToString::to_string).collect();
            serde_json::Value::from(ids).to_string()
        });
        let sender_name = sender.and_then(|sender| {
            sender_expression(&normalize_for_search(
                &query_words(&sender.name),
                &conn.search,
            ))
        });
        let own_in = sender.map(|sender| session_pairs(&sender.own_in));
        Some(Self {
            expression,
            server: query.server.map(|server| server.to_string()),
            sessions,
            chat: query.chat.as_ref().map(ToString::to_string),
            sender_ids,
            sender_name,
            own_in,
        })
    }
}

/// A hit as SQLite returns it, before decoding.
struct RawHit {
    pk: i64,
    server_id: String,
    session: String,
    chat_id: String,
    ts: i64,
    ord: i64,
    snippet: Option<String>,
}

impl RawHit {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            pk: row.get(0)?,
            server_id: row.get(1)?,
            session: row.get(2)?,
            chat_id: row.get(3)?,
            ts: row.get(4)?,
            ord: row.get(5)?,
            snippet: row.get(6)?,
        })
    }

    fn decode(self) -> Result<SearchHit, StoreError> {
        Ok(SearchHit {
            pk: MessagePk::new(self.pk),
            session: SessionKey {
                server: self
                    .server_id
                    .parse()
                    .map_err(|_| corrupt("messages", "server_id"))?,
                name: self.session,
            },
            chat_id: ChatId::parse(&self.chat_id).map_err(|_| corrupt("messages", "chat_id"))?,
            ts: self.ts,
            ord: self.ord,
            snippet: self.snippet.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use proptest::prelude::*;
    use proptest::test_runner::{TestCaseError, TestRunner};
    use rusqlite::Connection;

    use super::*;
    use crate::repo::messages::{self, Message, Place};
    use crate::repo::{MAX_PAGE_LIMIT, servers, sessions};
    use crate::search::NormalizeOptions;
    use crate::test_support::{self as support, TempDir};
    use crate::{Store, StoreOptions, WriteConn};

    fn chat_a() -> ChatId {
        support::chat_id("15550001111")
    }

    fn group() -> ChatId {
        ChatId::parse("120363000000000002@g.us").expect("valid")
    }

    fn empty() -> Page<SearchHit, MessageCursor> {
        Page {
            items: Vec::new(),
            next: None,
        }
    }

    /// A migrated connection with server 1's `default` session.
    fn seeded(dir: &TempDir) -> (Connection, SessionKey) {
        let conn = support::migrated_conn(dir);
        let key = support::seed_session(&conn);
        (conn, key)
    }

    fn store(conn: &Connection, message: &Message, sender: Option<&str>) -> MessagePk {
        support::store_and_index(&WriteConn::new(conn), message, sender).expect("stores")
    }

    /// Stores `bodies` in chat A, ts 1, 2, 3… Returns their row ids.
    fn store_bodies(conn: &Connection, key: &SessionKey, bodies: &[&str]) -> Vec<MessagePk> {
        bodies
            .iter()
            .enumerate()
            .map(|(n, body)| {
                let ts = i64::try_from(n).expect("fits") + 1;
                let message =
                    support::message_with_body(key, &chat_a(), &format!("M{n}"), ts, body);
                store(conn, &message, None)
            })
            .collect()
    }

    fn run(conn: &Connection, query: &SearchQuery) -> Page<SearchHit, MessageCursor> {
        search(&ReadConn::new(conn), query).expect("searches")
    }

    fn pks(conn: &Connection, text: &str) -> Vec<MessagePk> {
        support::search_pks(&ReadConn::new(conn), text)
    }

    /// R2, R5: the writer indexes and the readers search with the store's
    /// options.
    #[tokio::test]
    async fn inserts_and_queries_use_the_store_options() {
        for fold_teh_marbuta in [false, true] {
            let dir = TempDir::new("search-options");
            let options = StoreOptions {
                search: NormalizeOptions { fold_teh_marbuta },
                ..StoreOptions::default()
            };
            let store = Store::open_with(dir.path(), options).await.expect("opens");
            let pk = store
                .write(|conn| {
                    let key = support::seed_session_in(conn)?;
                    support::store_and_index(
                        conn,
                        &support::message_with_body(&key, &chat_a(), "A", 1, "مدرسة"),
                        None,
                    )
                })
                .await
                .expect("stores");
            let (heh, teh, indexed) = store
                .read(|conn| {
                    let indexed: String = conn.inner.query_row(
                        "SELECT body_norm FROM message_search",
                        [],
                        |row| row.get(0),
                    )?;
                    Ok((
                        support::search_pks(conn, "مدرسه"),
                        support::search_pks(conn, "مدرسة"),
                        indexed,
                    ))
                })
                .await
                .expect("searches");
            assert_eq!(teh, [pk], "fold_teh_marbuta = {fold_teh_marbuta}");
            if fold_teh_marbuta {
                assert_eq!((heh, indexed.as_str()), (vec![pk], "مدرسه"));
            } else {
                assert_eq!((heh, indexed.as_str()), (vec![], "مدرسة"));
            }
        }
    }

    /// R5, R7: each term becomes a quoted prefix; quotes inside a term are
    /// doubled; terms without a letter or digit, and controls, are dropped.
    #[test]
    fn match_expression_quotes_each_term_as_a_prefix() {
        let cases: &[(&str, Option<&str>)] = &[
            ("a b", Some(r#""a"* "b"*"#)),
            ("  hello   world ", Some(r#""hello"* "world"*"#)),
            (r#"a"b"#, Some(r#""a""b"*"#)),
            (r#""quoted""#, Some(r#""""quoted"""*"#)),
            ("and or not near", Some(r#""and"* "or"* "not"* "near"*"#)),
            ("near(a b)", Some(r#""near(a"* "b)"*"#)),
            ("a:b ^c -d +e", Some(r#""a:b"* "^c"* "-d"* "+e"*"#)),
            ("a\u{0}b", Some(r#""a"* "b"*"#)),
            ("hello\u{0}", Some(r#""hello"*"#)),
            ("a\u{2}b\u{3}", Some(r#""a"* "b"*"#)),
            ("مرح", Some(r#""مرح"*"#)),
            ("x \" * ( ) ^ - : ؟", Some(r#""x"*"#)),
            ("", None),
            ("   ", None),
            ("\"", None),
            ("\"\"", None),
            ("\"*\"", None),
            ("*", None),
            ("(", None),
            ("\u{0}", None),
            ("\u{064E}", None),
        ];
        for (normalized, expected) in cases {
            assert_eq!(
                match_expression(normalized).as_deref(),
                *expected,
                "{normalized:?}"
            );
        }
    }

    /// The first MAX_QUERY_CHARS characters of the query are read, so a huge
    /// paste isn't normalized in full: words after them are ignored, and a
    /// word cut by the end is searched as the prefix before it.
    #[test]
    fn search_reads_only_the_first_max_query_chars_of_the_text() {
        let dir = TempDir::new("search-long-query");
        let (conn, key) = seeded(&dir);
        let pk = store_bodies(&conn, &key, &["hello world"])[0];
        assert_eq!(MAX_QUERY_CHARS, 1024);
        let padding = " ".repeat(MAX_QUERY_CHARS - "hello".len() - "world".len());
        let fits = format!("hello{padding}world");
        assert_eq!(fits.chars().count(), MAX_QUERY_CHARS);
        assert_eq!(pks(&conn, &fits), [pk]);
        assert_eq!(pks(&conn, &format!("{fits} missing")), [pk]);
        assert_eq!(
            pks(&conn, &format!("{fits}missing")),
            [pk],
            "cut back to \"world\""
        );
        let cut = format!("{}helloXYZ", " ".repeat(MAX_QUERY_CHARS - 3));
        assert_eq!(pks(&conn, &cut), [pk], "searched as \"hel\"");
        assert_eq!(
            run(&conn, &SearchQuery::new("x".repeat(100_000), 10)),
            empty()
        );
    }

    /// R5: a repeated term is used once, and at most 32 terms are used.
    #[test]
    fn match_expression_dedupes_and_caps_terms() {
        assert_eq!(match_expression("a a b a").as_deref(), Some(r#""a"* "b"*"#));
        let many: Vec<String> = (0..100).map(|n| format!("t{n}")).collect();
        let expression = match_expression(&many.join(" ")).expect("has terms");
        let terms: Vec<&str> = expression.split(' ').collect();
        assert_eq!(MAX_QUERY_TERMS, 32);
        assert_eq!(terms.len(), MAX_QUERY_TERMS);
        assert_eq!(terms[0], r#""t0"*"#);
        assert_eq!(terms[31], r#""t31"*"#);
    }

    /// R5: a message must match every term.
    #[test]
    fn search_requires_every_term() {
        let dir = TempDir::new("search-every-term");
        let (conn, key) = seeded(&dir);
        let pks_ = store_bodies(
            &conn,
            &key,
            &["red apple", "green apple", "red pepper", "apple red ripe"],
        );
        assert_eq!(pks(&conn, "red apple"), [pks_[3], pks_[0]]);
        assert_eq!(pks(&conn, "apple"), [pks_[3], pks_[1], pks_[0]]);
        assert_eq!(pks(&conn, "red green"), []);
    }

    /// R5: each term matches words it starts, not words it is inside.
    #[test]
    fn search_matches_terms_as_prefixes() {
        let dir = TempDir::new("search-prefix");
        let (conn, key) = seeded(&dir);
        let pks_ = store_bodies(&conn, &key, &["mobile phone", "telephone", "مرحبا بكم"]);
        assert_eq!(pks(&conn, "pho"), [pks_[0]]);
        assert_eq!(pks(&conn, "phone"), [pks_[0]]);
        assert_eq!(pks(&conn, "tele"), [pks_[1]]);
        assert_eq!(pks(&conn, "hone"), []);
        assert_eq!(pks(&conn, "مرح"), [pks_[2]]);
        assert_eq!(pks(&conn, "رحبا"), []);
    }

    /// R3, R5: the sender name is searchable too.
    #[test]
    fn search_finds_sender_names() {
        let dir = TempDir::new("search-sender");
        let (conn, key) = seeded(&dir);
        let message = support::message_with_body(&key, &group(), "A", 1, "see you soon");
        let pk = store(&conn, &message, Some("Layla Hassan"));
        let other = support::message_with_body(&key, &group(), "B", 2, "who is layl?");
        let other_pk = store(&conn, &other, Some("Omar"));
        assert_eq!(pks(&conn, "hassan"), [pk]);
        assert_eq!(pks(&conn, "LAYL"), [other_pk, pk]);
        assert_eq!(
            pks(&conn, "layla soon"),
            [pk],
            "terms can match either column"
        );
    }

    /// A message revoked ("deleted for everyone") disappears from results,
    /// by its text and by its sender name, though its row and its stored
    /// body are kept. Paging still fills whole pages from the rest.
    #[test]
    fn revoked_message_disappears_from_results() {
        let dir = TempDir::new("search-revoked");
        let (conn, key) = seeded(&dir);
        let secret = support::message_with_body(&key, &chat_a(), "S", 3, "the secret plan");
        let secret_pk = store(&conn, &secret, Some("Sara"));
        let kept = store_bodies(&conn, &key, &["plan one", "plan two"]);
        assert_eq!(pks(&conn, "plan"), [secret_pk, kept[1], kept[0]]);

        let revoked = Message {
            revoked: true,
            ..secret
        };
        assert_eq!(store(&conn, &revoked, Some("Sara")), secret_pk);
        assert_eq!(pks(&conn, "secret"), []);
        assert_eq!(pks(&conn, "sara"), []);
        assert_eq!(pks(&conn, "plan"), [kept[1], kept[0]]);
        let page = run(&conn, &SearchQuery::new("plan", 1));
        assert_eq!(
            page.items.iter().map(|hit| hit.pk).collect::<Vec<_>>(),
            [kept[1]]
        );
        assert!(page.next.is_some(), "a full page has a next");

        let unrevoked = Message {
            revoked: false,
            ..revoked
        };
        store(&conn, &unrevoked, Some("Sara"));
        assert_eq!(pks(&conn, "secret"), [secret_pk]);
    }

    /// R5, R7: a double quote inside a term is searched as text and never
    /// breaks the FTS5 query.
    #[test]
    fn search_escapes_double_quotes_inside_terms() {
        let dir = TempDir::new("search-quotes");
        let (conn, key) = seeded(&dir);
        let pk = store_bodies(&conn, &key, &["say a\"b now"])[0];
        assert_eq!(pks(&conn, "a\"b"), [pk]);
        assert_eq!(pks(&conn, "\"say"), [pk]);
        assert_eq!(pks(&conn, "now\""), [pk]);
    }

    /// R5: the server, session and chat filters all hold together.
    #[test]
    fn search_filters_by_server_session_and_chat() {
        let dir = TempDir::new("search-filters");
        let (conn, default) = seeded(&dir);
        let work = support::session_key(support::server_id(1), "work");
        let second = support::session_key(support::server_id(2), "default");
        servers::insert(&WriteConn::new(&conn), &support::server(2)).expect("inserts");
        for key in [&work, &second] {
            sessions::upsert(&WriteConn::new(&conn), &support::session(key.clone()))
                .expect("inserts");
        }
        let chat_b = support::chat_id("15550002222");
        let in_a = store(
            &conn,
            &support::message_with_body(&default, &chat_a(), "A", 1, "hello"),
            None,
        );
        let in_b = store(
            &conn,
            &support::message_with_body(&default, &chat_b, "B", 2, "hello"),
            None,
        );
        let in_work = store(
            &conn,
            &support::message_with_body(&work, &chat_a(), "W", 3, "hello"),
            None,
        );
        let in_second = store(
            &conn,
            &support::message_with_body(&second, &chat_a(), "S", 4, "hello"),
            None,
        );
        let found = |server: Option<u8>, session: Option<&SessionKey>, chat: Option<&ChatId>| {
            let query = SearchQuery {
                server: server.map(support::server_id),
                sessions: session.cloned().into_iter().collect(),
                chat: chat.cloned(),
                ..SearchQuery::new("hello", 50)
            };
            run(&conn, &query)
                .items
                .into_iter()
                .map(|hit| hit.pk)
                .collect::<Vec<_>>()
        };
        assert_eq!(found(None, None, None), [in_second, in_work, in_b, in_a]);
        assert_eq!(found(Some(1), None, None), [in_work, in_b, in_a]);
        assert_eq!(found(Some(2), None, None), [in_second]);
        assert_eq!(found(None, Some(&default), None), [in_b, in_a]);
        assert_eq!(found(None, Some(&work), None), [in_work]);
        assert_eq!(found(None, Some(&second), None), [in_second]);
        assert_eq!(
            found(None, None, Some(&chat_a())),
            [in_second, in_work, in_a]
        );
        assert_eq!(found(None, Some(&default), Some(&chat_b)), [in_b]);
        assert_eq!(found(Some(1), None, Some(&chat_a())), [in_work, in_a]);
        assert_eq!(found(Some(2), Some(&default), None), []);
    }

    /// Server 1's `default` and `work` sessions and server 2's `default`,
    /// each with a "hello" in chat A at ts 1, 2 and 3. Returns the
    /// sessions and the three row ids.
    fn three_sessions(conn: &Connection) -> ([SessionKey; 3], [MessagePk; 3]) {
        let default = support::seed_session(conn);
        let work = support::session_key(support::server_id(1), "work");
        let second = support::session_key(support::server_id(2), "default");
        servers::insert(&WriteConn::new(conn), &support::server(2)).expect("inserts");
        for key in [&work, &second] {
            sessions::upsert(&WriteConn::new(conn), &support::session(key.clone()))
                .expect("inserts");
        }
        let keys = [default, work, second];
        let pks = [0, 1, 2].map(|n| {
            let ts = i64::from(u8::try_from(n).expect("fits")) + 1;
            let message =
                support::message_with_body(&keys[n], &chat_a(), &format!("H{n}"), ts, "hello");
            store(conn, &message, None)
        });
        (keys, pks)
    }

    fn found(conn: &Connection, query: SearchQuery) -> Vec<MessagePk> {
        run(conn, &query)
            .items
            .into_iter()
            .map(|hit| hit.pk)
            .collect()
    }

    /// Spec M3-21, R1, AC3: `sessions` keeps the messages of any of the
    /// sessions listed, each on its own server; empty keeps every session's.
    #[test]
    fn search_filters_by_several_sessions() {
        let dir = TempDir::new("search-sessions");
        let conn = support::migrated_conn(&dir);
        let ([default, work, second], [in_default, in_work, in_second]) = three_sessions(&conn);
        let with = |sessions: &[&SessionKey]| SearchQuery {
            sessions: sessions.iter().map(|key| (*key).clone()).collect(),
            ..SearchQuery::new("hello", 50)
        };
        assert_eq!(found(&conn, with(&[])), [in_second, in_work, in_default]);
        assert_eq!(
            found(&conn, with(&[&default, &second])),
            [in_second, in_default]
        );
        assert_eq!(found(&conn, with(&[&work])), [in_work]);
        assert_eq!(
            found(&conn, with(&[&second, &work, &default])),
            [in_second, in_work, in_default]
        );
        // Server 2's `default` is not server 1's.
        let other = support::session_key(support::server_id(2), "work");
        assert_eq!(found(&conn, with(&[&other])), []);
        assert_eq!(
            found(
                &conn,
                SearchQuery {
                    server: Some(support::server_id(1)),
                    ..with(&[&second])
                }
            ),
            [],
            "server and sessions both hold"
        );
    }

    /// Spec M3-21, R1, AC3 (review H1, H2): the sender filter keeps a
    /// message whose `sender_id` is one of its ids, whose indexed sender
    /// name has a word starting with each word of its name, normalized, or
    /// that is the account's own in one of its sessions. A body that has
    /// the name doesn't count; an empty filter keeps nothing.
    #[test]
    fn search_filters_by_sender_ids_name_or_own_messages() {
        let dir = TempDir::new("search-sender-filter");
        let (conn, key) = seeded(&dir);
        let layla_id = support::chat_id("15550001001");
        let omar_id = support::chat_id("15550001002");
        let from = |bare: &str, ts: i64, body: &str, sender: &ChatId| Message {
            sender_id: Some(sender.clone()),
            ..support::message_with_body(&key, &group(), bare, ts, body)
        };
        let layla = store(
            &conn,
            &from("A", 1, "lunch at one", &layla_id),
            Some("Layla Hassan"),
        );
        let omar = store(
            &conn,
            &from("B", 2, "lunch with Layla", &omar_id),
            Some("Omar"),
        );
        let unnamed = store(&conn, &from("C", 3, "lunch later", &layla_id), None);
        let arabic = store(
            &conn,
            &from("D", 4, "lunch soon", &omar_id),
            Some("أحمد عليّ"),
        );
        let own_message = Message {
            id: waha_types::MessageId::parse("true_120363000000000002@g.us_E").expect("valid"),
            ..from("E", 5, "lunch for me", &omar_id)
        };
        let own = store(&conn, &own_message, None);
        let by = |filter: SenderFilter| {
            found(
                &conn,
                SearchQuery {
                    sender: Some(filter),
                    ..SearchQuery::new("lunch", 50)
                },
            )
        };
        let ids = |ids: &[&ChatId]| SenderFilter {
            ids: ids.iter().map(|id| (*id).clone()).collect(),
            ..SenderFilter::default()
        };
        let name = |name: &str| SenderFilter {
            name: name.to_owned(),
            ..SenderFilter::default()
        };
        assert_eq!(by(ids(&[&layla_id])), [unnamed, layla], "by sender_id");
        assert_eq!(
            by(ids(&[&layla_id, &omar_id])),
            [own, arabic, unnamed, omar, layla]
        );
        assert_eq!(by(name("layla")), [layla], "by name, not by the body");
        assert_eq!(by(name("LAY HAS")), [layla], "every word, each a prefix");
        assert_eq!(by(name("hassan omar")), []);
        assert_eq!(by(name("احمد علي")), [arabic], "normalized as the index is");
        assert_eq!(by(name("@@")), [], "no letter or digit, no error");
        let own_in = |sessions: Vec<SessionKey>| SenderFilter {
            own_in: sessions,
            ..SenderFilter::default()
        };
        assert_eq!(by(own_in(vec![key.clone()])), [own], "the account's own");
        let other = support::session_key(support::server_id(1), "other");
        assert_eq!(by(own_in(vec![other])), [], "in another session");
        assert_eq!(
            by(SenderFilter {
                ids: vec![omar_id.clone()],
                name: "layla".to_owned(),
                own_in: Vec::new(),
            }),
            [own, arabic, omar, layla],
            "any of them"
        );
        assert_eq!(
            by(SenderFilter::default()),
            [],
            "an empty filter keeps none"
        );
        assert_eq!(
            found(&conn, SearchQuery::new("lunch", 50)),
            [own, arabic, unnamed, omar, layla]
        );
    }

    /// Review 2 L3: a term is kept when the index makes a word of it, as
    /// SQLite's tokenizer decides, not by Rust's tables: a private-use
    /// character is a word to the index, and finds what has it.
    #[test]
    fn a_term_the_index_makes_a_word_of_is_searched() {
        let dir = TempDir::new("search-private-use");
        let (conn, key) = seeded(&dir);
        let pk = store_bodies(&conn, &key, &["see \u{E000} now"])[0];
        assert_eq!(pks(&conn, "\u{E000}"), [pk]);
    }

    /// Spec M3-21, lead decision: search leaves out status updates and
    /// channels, as the inbox does (spec M3-08, R2), and so does the count.
    /// Each kind of chat is searched exactly when
    /// `chats::listed_in_inbox` says the inbox lists it: the two rules are
    /// one. The ids are stored as `ChatId`'s text.
    #[test]
    fn search_and_count_leave_out_what_the_inbox_never_lists() {
        let dir = TempDir::new("search-listed");
        let (conn, key) = seeded(&dir);
        let ids = [
            "15550001111@c.us",
            "status@broadcast",
            "100000000000001@lid",
            "120363000000000003@newsletter",
            "120363000000000002@g.us",
            "1234567890@broadcast",
        ];
        let mut expected = Vec::new();
        for (n, id) in ids.iter().enumerate() {
            let chat = ChatId::parse(id).expect("a chat id");
            let ts = i64::try_from(n).expect("fits") + 1;
            let message = support::message_with_body(&key, &chat, &format!("M{n}"), ts, "hello");
            let pk = store(&conn, &message, None);
            let stored: String = conn
                .query_row(
                    "SELECT chat_id FROM messages WHERE pk = ?1",
                    [pk.get()],
                    |row| row.get(0),
                )
                .expect("reads");
            assert_eq!(stored, *id, "stored as its text");
            if crate::repo::chats::listed_in_inbox(&chat) {
                expected.push(pk);
            }
        }
        expected.reverse();
        assert_eq!(expected.len(), 4);
        assert_eq!(pks(&conn, "hello"), expected);
        let counted = count(&ReadConn::new(&conn), &SearchQuery::new("hello", 1), 1_000);
        assert_eq!(counted.expect("counts"), expected.len());
    }

    /// Spec M3-21, R1, AC3: `from_ts` and `to_ts` are inclusive bounds on
    /// the time a message was sent.
    #[test]
    fn search_filters_by_an_inclusive_date_range() {
        let dir = TempDir::new("search-dates");
        let (conn, key) = seeded(&dir);
        let pks = store_bodies(
            &conn,
            &key,
            &["plan a", "plan b", "plan c", "plan d", "plan e"],
        );
        let between = |from: Option<i64>, to: Option<i64>| {
            found(
                &conn,
                SearchQuery {
                    from_ts: from,
                    to_ts: to,
                    ..SearchQuery::new("plan", 50)
                },
            )
        };
        assert_eq!(
            between(None, None),
            [pks[4], pks[3], pks[2], pks[1], pks[0]]
        );
        assert_eq!(between(Some(2), Some(4)), [pks[3], pks[2], pks[1]]);
        assert_eq!(between(Some(4), None), [pks[4], pks[3]]);
        assert_eq!(between(None, Some(1)), [pks[0]]);
        assert_eq!(between(Some(3), Some(3)), [pks[2]]);
        assert_eq!(between(Some(4), Some(2)), []);
    }

    /// Spec M3-21, design notes: the count of a query's matches, with its
    /// filters, up to a cap; its cursor and limit don't count.
    #[test]
    fn count_counts_matches_with_the_filters_up_to_the_cap() {
        let dir = TempDir::new("search-count");
        let conn = support::migrated_conn(&dir);
        let ([default, _, second], _) = three_sessions(&conn);
        conn.execute_batch("BEGIN").expect("begins");
        store_bodies(&conn, &default, &["hello again"; 7]);
        conn.execute_batch("COMMIT").expect("commits");
        let count_of = |query: SearchQuery, cap: usize| {
            count(&ReadConn::new(&conn), &query, cap).expect("counts")
        };
        assert_eq!(count_of(SearchQuery::new("hello", 1), 1_000), 10);
        assert_eq!(count_of(SearchQuery::new("hello", 1), 10), 10);
        assert_eq!(count_of(SearchQuery::new("hello", 1), 4), 4, "capped");
        assert_eq!(count_of(SearchQuery::new("again", 0), 1_000), 7);
        assert_eq!(
            count_of(
                SearchQuery {
                    sessions: vec![second],
                    ..SearchQuery::new("hello", 1)
                },
                1_000
            ),
            1
        );
        let page = run(&conn, &SearchQuery::new("hello", 3));
        assert_eq!(
            count_of(
                SearchQuery {
                    cursor: page.next,
                    ..SearchQuery::new("hello", 3)
                },
                1_000
            ),
            10,
            "the cursor doesn't count"
        );
        assert_eq!(count_of(SearchQuery::new("missing", 1), 1_000), 0);
        assert_eq!(count_of(SearchQuery::new("\"*(", 1), 1_000), 0);
        assert_eq!(count_of(SearchQuery::new("hello", 1), 0), 0);
    }

    /// Spec M3-06e, R2: a chat's hits come in its thread's order. In one
    /// second, the rows a history page stored under the others are the
    /// oldest, though their row ids are the highest: a page of one hit at a
    /// time picks its hit by that order, hands out its cursor and goes on
    /// past it, each hit once.
    #[test]
    fn hits_in_one_second_come_in_the_threads_order() {
        let dir = TempDir::new("search-thread-order");
        let (conn, key) = seeded(&dir);
        let write = WriteConn::new(&conn);
        let mut stored = Vec::new();
        for (bare, place) in [
            ("A", Place::Above),
            ("B", Place::Above),
            ("X", Place::Below),
            ("Y", Place::Below),
        ] {
            let message = support::message_with_body(&key, &chat_a(), bare, 7, "hello");
            let at = messages::upsert_at(&write, &message, place).expect("stores");
            crate::search::index_message(&write, at.pk, message.body.as_deref(), None)
                .expect("indexes");
            stored.push(at);
        }
        let (a, b, x, y) = (stored[0], stored[1], stored[2], stored[3]);

        let all = run(&conn, &SearchQuery::new("hello", 10));
        let cursors: Vec<MessageCursor> = all.items.iter().map(SearchHit::cursor).collect();
        assert_eq!(cursors, [b, a, x, y]);
        let mut paged = Vec::new();
        let mut cursor = None;
        loop {
            let page = run(
                &conn,
                &SearchQuery {
                    cursor,
                    ..SearchQuery::new("hello", 1)
                },
            );
            paged.extend(page.items.iter().map(SearchHit::cursor));
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(paged, [b, a, x, y]);
    }

    /// R5: pages run newest first by `(ts, ord, pk)`, and the cursor continues
    /// just past the last hit, through equal timestamps, with nothing
    /// repeated or skipped.
    #[test]
    fn search_pages_newest_first_with_a_ts_pk_cursor() {
        let dir = TempDir::new("search-paging");
        let (conn, key) = seeded(&dir);
        conn.execute_batch("BEGIN").expect("begins");
        // 7919 is prime to 50, so the timestamps come out of order, about
        // three per value; every other message doesn't match.
        let mut matching = Vec::new();
        for n in 0..100_i64 {
            let ts = (n * 7919) % 50 / 3;
            let body = if n % 2 == 0 { "hello there" } else { "goodbye" };
            let message =
                support::message_with_body(&key, &chat_a(), &format!("M{n:03}"), ts, body);
            let pk = store(&conn, &message, None);
            if n % 2 == 0 {
                matching.push(MessageCursor { ts, ord: 0, pk });
            }
        }
        conn.execute_batch("COMMIT").expect("commits");
        matching.sort();
        matching.reverse();

        let mut walked = Vec::new();
        let mut query = SearchQuery::new("hello", 7);
        loop {
            let page = run(&conn, &query);
            assert!(page.items.len() <= 7);
            if let Some(next) = page.next {
                assert_eq!(Some(next), page.items.last().map(SearchHit::cursor));
            }
            walked.extend(page.items.iter().map(SearchHit::cursor));
            match page.next {
                Some(next) => query.cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(walked, matching);
        let unique: HashSet<MessagePk> = walked.iter().map(|c| c.pk).collect();
        assert_eq!(unique.len(), 50);
    }

    #[test]
    fn search_limit_zero_is_empty_and_large_limits_are_capped() {
        let dir = TempDir::new("search-limits");
        let (conn, key) = seeded(&dir);
        conn.execute_batch("BEGIN").expect("begins");
        store_bodies(&conn, &key, &["hello"; 503]);
        conn.execute_batch("COMMIT").expect("commits");
        assert_eq!(run(&conn, &SearchQuery::new("hello", 0)), empty());
        let capped = run(&conn, &SearchQuery::new("hello", 9_999));
        assert_eq!(capped.items.len(), MAX_PAGE_LIMIT);
        assert!(capped.next.is_some());
        let rest = run(
            &conn,
            &SearchQuery {
                cursor: capped.next,
                ..SearchQuery::new("hello", 9_999)
            },
        );
        assert_eq!(rest.items.len(), 3);
        assert_eq!(rest.next, None);
    }

    /// R6: a hit has the message's row id, session, chat and time, and a
    /// snippet of normalized text with each matched word marked.
    #[test]
    fn search_hit_has_pk_chat_ts_and_a_marked_snippet() {
        let dir = TempDir::new("search-hit");
        let (conn, key) = seeded(&dir);
        let message =
            support::message_with_body(&key, &group(), "A", 1_767_139_200, "The QUICK brown fox");
        let pk = store(&conn, &message, Some("Sara"));
        let page = run(&conn, &SearchQuery::new("quick", 10));
        assert_eq!(
            page.items,
            [SearchHit {
                pk,
                session: key.clone(),
                chat_id: group(),
                ts: 1_767_139_200,
                ord: 0,
                snippet: "the \u{2}quick\u{3} brown fox".to_owned(),
            }]
        );
        let by_sender = run(&conn, &SearchQuery::new("sar", 10));
        assert_eq!(by_sender.items[0].snippet, "\u{2}sara\u{3}");
        let both = run(&conn, &SearchQuery::new("fox the", 10));
        assert_eq!(
            both.items[0].snippet,
            "\u{2}the\u{3} quick brown \u{2}fox\u{3}"
        );

        let words: Vec<String> = (0..40).map(|n| format!("w{n}")).collect();
        let long = support::message_with_body(&key, &group(), "B", 2, &words.join(" "));
        store(&conn, &long, None);
        let cut = run(&conn, &SearchQuery::new("w20", 10));
        let snippet = &cut.items[0].snippet;
        assert!(snippet.contains("\u{2}w20\u{3}"), "{snippet:?}");
        assert!(
            snippet.starts_with('…') && snippet.ends_with('…'),
            "{snippet:?}"
        );
        assert_eq!(snippet.split_whitespace().count(), 12, "{snippet:?}");
    }

    /// R6: a body's own control characters (U+0002, U+0003, NUL) never show
    /// up as markers, nor cut the snippet short.
    #[test]
    fn snippet_markers_are_only_the_real_ones_when_the_body_has_control_characters() {
        let dir = TempDir::new("search-controls");
        let (conn, key) = seeded(&dir);
        let body = "a \u{2}fake\u{3} mark, a \u{0} nul, then the target word";
        store_bodies(&conn, &key, &[body]);
        let page = run(&conn, &SearchQuery::new("target", 10));
        let snippet = &page.items[0].snippet;
        assert_eq!(snippet.matches(SNIPPET_START).count(), 1, "{snippet:?}");
        assert_eq!(snippet.matches(SNIPPET_END).count(), 1, "{snippet:?}");
        assert!(snippet.contains("\u{2}target\u{3} word"), "{snippet:?}");
        assert!(!snippet.contains('\u{0}'), "{snippet:?}");
        let fake = run(&conn, &SearchQuery::new("fake", 10));
        assert_eq!(fake.items[0].snippet.matches(SNIPPET_START).count(), 1);
    }

    /// AC6, R7: queries with no letter or digit after normalization give an
    /// empty page, never an SQL error.
    #[test]
    fn queries_without_letters_or_digits_return_an_empty_page() {
        let dir = TempDir::new("search-no-letters");
        let (conn, key) = seeded(&dir);
        store_bodies(&conn, &key, &["anything at all", "مرحبا بكم"]);
        for text in [
            "\"",
            "*",
            "(",
            ")",
            "\"\"",
            "\"*\"",
            "^",
            "-",
            ":",
            "+",
            "{",
            "}",
            "",
            "   ",
            "\t\n",
            "؟",
            "ـــ",
            "\u{064E}",
            "\u{0651}\u{064B}",
            "\u{0}",
            "\u{2}\u{3}",
            "( * )",
        ] {
            let query = SearchQuery::new(text, 10);
            assert_eq!(
                search(&ReadConn::new(&conn), &query).expect("no SQL error"),
                empty(),
                "{text:?}"
            );
        }
    }

    /// Open question 2 on #31, not answered yet: a mark the normalization
    /// keeps, such as superscript alef (U+0670), splits the word in the
    /// index. FTS5's unicode61 tokenizer counts only letters, digits and
    /// private-use characters as word characters, plus the combining marks
    /// U+0300–U+0331 it can fold away. So `الرحمٰن` is indexed as `الرحم` and
    /// `ن`: its plain spelling `الرحمن` doesn't find it, while its marked
    /// form and the part before the mark do. Pinned until the owner
    /// answers; if the marks are removed, `الرحمن` finds it.
    #[test]
    fn a_kept_arabic_mark_splits_the_word_in_the_index() {
        let dir = TempDir::new("search-marks");
        let (conn, key) = seeded(&dir);
        let ids = store_bodies(
            &conn,
            &key,
            &[
                "بسم الله الرحم\u{0670}ن الرحيم",
                "ه\u{0670}ذا الكتاب",
                "قال الل\u{0651}\u{0670}ه",
            ],
        );
        assert_eq!(pks(&conn, "الرحمن"), []);
        assert_eq!(pks(&conn, "الرحم\u{0670}ن"), [ids[0]]);
        assert_eq!(pks(&conn, "الرحم"), [ids[0]]);
        assert_eq!(pks(&conn, "هذا"), []);
        assert_eq!(pks(&conn, "ه\u{0670}ذا"), [ids[1]]);
        assert_eq!(pks(&conn, "الله"), [ids[0]]);
        assert_eq!(pks(&conn, "الل\u{0651}\u{0670}ه"), [ids[2]]);
        // The marked form matches both parts as one phrase, marked as one.
        let page = run(&conn, &SearchQuery::new("الرحم\u{0670}ن", 10));
        assert_eq!(
            page.items[0].snippet,
            "بسم الله \u{2}الرحم\u{0670}ن\u{3} الرحيم"
        );
    }

    /// AC6: `"`, `*`, `AND` and `(` each give an empty page, even on a
    /// store with words that start with "and".
    #[test]
    fn ac6_syntax_queries_give_an_empty_page_on_a_store_with_and_words() {
        let dir = TempDir::new("search-ac6");
        let (conn, key) = seeded(&dir);
        store_bodies(
            &conn,
            &key,
            &["salt and pepper", "my android phone", "anything at all"],
        );
        for text in ["\"", "*", "AND", "("] {
            let query = SearchQuery::new(text, 10);
            assert_eq!(
                search(&ReadConn::new(&conn), &query).expect("no SQL error"),
                empty(),
                "{text:?}"
            );
        }
    }

    /// AC6, R5, R7: FTS5 reads `AND`, `OR` and `NOT` as operators only in
    /// capitals, and `search` drops a query word that is exactly one of
    /// them, as syntax like `"`, `*` and `(`. Any other spelling (`and`,
    /// `And`, `"AND"`) is a word, searched as a prefix like any other. The
    /// remaining terms are all still required, and none of it is ever an SQL
    /// error.
    #[test]
    fn fts5_operator_words_in_capitals_are_dropped_as_syntax() {
        let dir = TempDir::new("search-operators");
        let (conn, key) = seeded(&dir);
        let ids = store_bodies(
            &conn,
            &key,
            &[
                "salt and pepper",
                "my android phone",
                "bread or rice",
                "not now",
                "near the door",
            ],
        );
        for text in ["AND", "OR", "NOT", "AND OR NOT", "( AND )"] {
            assert_eq!(run(&conn, &SearchQuery::new(text, 10)), empty(), "{text:?}");
        }
        assert_eq!(pks(&conn, "and"), [ids[1], ids[0]]);
        assert_eq!(pks(&conn, "And"), [ids[1], ids[0]]);
        // Quoted, it is a word, as FTS5 reads it.
        assert_eq!(pks(&conn, "\"AND\""), [ids[1], ids[0]]);
        assert_eq!(pks(&conn, "or"), [ids[2]]);
        assert_eq!(pks(&conn, "Not"), [ids[3]]);
        assert_eq!(pks(&conn, "near"), [ids[4]]);
        assert_eq!(pks(&conn, "salt AND pepper"), [ids[0]]);
        assert_eq!(pks(&conn, "bread OR rice"), [ids[2]]);
        assert_eq!(pks(&conn, "pepper NOT salt"), [ids[0]]);
        assert_eq!(pks(&conn, "bread OR pepper"), []);
        assert_eq!(pks(&conn, "NEAR(bread rice)"), []);
    }

    /// R5: FTS5 reads `NEAR` as syntax only when `(` follows it (`NEAR(a
    /// b)`); on its own, even in capitals, FTS5 reads it as the word "near".
    /// So `search` keeps it as a word: someone typing with caps lock on
    /// (`MEET NEAR STATION`) still finds "meet near the station".
    #[test]
    fn near_in_capitals_is_a_word_as_fts5_reads_it() {
        let dir = TempDir::new("search-near");
        let (conn, key) = seeded(&dir);
        let ids = store_bodies(
            &conn,
            &key,
            &["near the door", "meet near the station", "nearby"],
        );
        // What FTS5 itself does with a bare NEAR: it is the word "near".
        let bare: Vec<i64> = conn
            .prepare(
                "SELECT rowid FROM messages_fts WHERE messages_fts MATCH 'NEAR' ORDER BY rowid",
            )
            .expect("prepares")
            .query_map([], |row| row.get(0))
            .expect("runs")
            .collect::<Result<_, _>>()
            .expect("reads");
        assert_eq!(bare, [ids[0].get(), ids[1].get()]);
        assert_eq!(pks(&conn, "NEAR"), [ids[2], ids[1], ids[0]]);
        assert_eq!(pks(&conn, "MEET NEAR STATION"), [ids[1]]);
        assert_eq!(pks(&conn, "NEAR door"), [ids[0]]);
    }

    /// Pieces of FTS5 query syntax, and text the normalization changes.
    const QUERY_PIECES: &[&str] = &[
        "\"",
        "*",
        "(",
        ")",
        "^",
        ":",
        "-",
        "+",
        "{",
        "}",
        ",",
        " ",
        "AND",
        "OR",
        "NOT",
        "NEAR",
        "NEAR(",
        "body_norm:",
        "sender_norm:",
        "a",
        "b",
        "salt",
        "مرح",
        "\u{0640}",
        "\u{064E}",
        "\u{0}",
        "\u{2}",
        "\u{3}",
        "\u{200C}",
        "'",
        ";",
        "--",
    ];

    /// R7, AC6: no query text gives an error.
    #[test]
    fn prop_search_never_errors_on_any_query_text() {
        let dir = TempDir::new("search-prop");
        let (conn, key) = seeded(&dir);
        store_bodies(
            &conn,
            &key,
            &[
                "salt and pepper",
                "bread or rice",
                "near the body_norm",
                "مرحبا بكم",
            ],
        );
        let any_text = proptest::collection::vec(any::<char>(), 0..48)
            .prop_map(|chars| chars.into_iter().collect::<String>());
        let syntax = proptest::collection::vec(proptest::sample::select(QUERY_PIECES), 0..12)
            .prop_map(|pieces| pieces.concat());
        let mut runner = TestRunner::new(ProptestConfig::with_cases(512));
        runner
            .run(&prop_oneof![any_text, syntax], |text| {
                search(&ReadConn::new(&conn), &SearchQuery::new(text, 10))
                    .map(drop)
                    .map_err(|error| TestCaseError::fail(error.to_string()))
            })
            .expect("every query runs");
    }

    /// R5, R6: the query runs in two steps, so the cost of a page doesn't
    /// grow with the snippets of every match.
    ///
    /// 1. `page`: the page's row ids. It starts from the FTS5 index (`M`: a
    ///    MATCH) and reads each matching message by its primary key; it
    ///    never scans `messages`. The matches are sorted by `(ts, ord, pk)`
    ///    (the FTS5 rowid is the pk, not the time, so no index gives that order)
    ///    and cut to the page. No snippet is computed here: SQLite computes
    ///    every result column before a row goes into the sorter, and
    ///    `snippet()` reads and tokenizes the whole message again.
    ///    The sessions filter and the sender filter's ids, name MATCH and
    ///    sessions (spec M3-21, R1) are list subqueries: each runs once,
    ///    into a Bloom filter and an ephemeral index, not once per match.
    /// 2. The same MATCH, joined to `page` through a Bloom filter and an
    ///    index on its pk, so `snippet()` runs only for the page's rows.
    ///
    /// Pinned word for word (the SQLite build is bundled, so the text is the
    /// same on every OS).
    #[test]
    fn search_query_pages_row_ids_first_and_snippets_only_the_page() {
        let dir = TempDir::new("search-plan");
        let conn = support::migrated_conn(&dir);
        assert_eq!(
            support::query_plan(&conn, SEARCH),
            "MATERIALIZE page\n\
             SCAN messages_fts VIRTUAL TABLE INDEX 0:M2\n\
             SEARCH m USING INTEGER PRIMARY KEY (rowid=?)\n\
             LIST SUBQUERY 1\n\
             SCAN s VIRTUAL TABLE INDEX 1:\n\
             CREATE BLOOM FILTER\n\
             LIST SUBQUERY 2\n\
             SCAN i VIRTUAL TABLE INDEX 1:\n\
             CREATE BLOOM FILTER\n\
             LIST SUBQUERY 3\n\
             SCAN messages_fts VIRTUAL TABLE INDEX 0:M2\n\
             CREATE BLOOM FILTER\n\
             LIST SUBQUERY 4\n\
             SCAN o VIRTUAL TABLE INDEX 1:\n\
             CREATE BLOOM FILTER\n\
             USE TEMP B-TREE FOR ORDER BY\n\
             SCAN messages_fts VIRTUAL TABLE INDEX 0:M2\n\
             BLOOM FILTER ON page (pk=?)\n\
             SEARCH page USING AUTOMATIC COVERING INDEX (pk=?)\n\
             USE TEMP B-TREE FOR ORDER BY"
        );
    }

    /// Spec M3-21, design notes: the count starts from the FTS5 index,
    /// reads each match by its primary key with the same list subqueries as
    /// [`SEARCH`], and sorts nothing.
    #[test]
    fn count_query_reads_matches_by_primary_key_and_sorts_nothing() {
        let dir = TempDir::new("search-count-plan");
        let conn = support::migrated_conn(&dir);
        assert_eq!(
            support::query_plan(&conn, COUNT),
            "CO-ROUTINE (subquery-5)\n\
             SCAN messages_fts VIRTUAL TABLE INDEX 0:M2\n\
             SEARCH m USING INTEGER PRIMARY KEY (rowid=?)\n\
             LIST SUBQUERY 1\n\
             SCAN s VIRTUAL TABLE INDEX 1:\n\
             CREATE BLOOM FILTER\n\
             LIST SUBQUERY 2\n\
             SCAN i VIRTUAL TABLE INDEX 1:\n\
             CREATE BLOOM FILTER\n\
             LIST SUBQUERY 3\n\
             SCAN messages_fts VIRTUAL TABLE INDEX 0:M2\n\
             CREATE BLOOM FILTER\n\
             LIST SUBQUERY 4\n\
             SCAN o VIRTUAL TABLE INDEX 1:\n\
             CREATE BLOOM FILTER\n\
             SCAN (subquery-5)"
        );
    }
}
