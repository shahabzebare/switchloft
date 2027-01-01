//! Full-text search over messages (spec M1-11, Plan §4.5).
//!
//! - [`normalize_for_search`] turns text into the form the index holds:
//!   Arabic letter variants folded, tatweel, harakat and ZWNJ removed,
//!   lowercased. The same function, with the store's [`NormalizeOptions`],
//!   runs on indexed text and on query text.
//! - [`index_message`] stores a message's normalized body and sender name
//!   in `message_search`, whose triggers keep the FTS5 index `messages_fts`
//!   in sync. Call it in the same write operation as
//!   [`messages::upsert`](crate::repo::messages::upsert), with the body that
//!   was stored. [`index_body`] does the same for the body alone, and keeps
//!   the sender name that is indexed.
//! - [`search`] pages through the messages that have a word starting with
//!   each query word, newest first, with a marked snippet per hit. Revoked
//!   messages are left out. Its filters (spec M3-21, R1) are a server,
//!   sessions, a chat, senders ([`SenderFilter`]: ids, the indexed sender
//!   name, the account's own messages) and a time range; [`count`] counts
//!   what it finds, up to a cap.
//! - [`normalize_with_sources`] normalizes like [`normalize_for_search`],
//!   and says where each normalized character came from; [`index_words`]
//!   splits normalized text into the index's words, as SQLite's tokenizer
//!   does, and [`term_words`] and [`find_term`] find a query's terms in
//!   them: with them the search UI highlights a hit in the original text
//!   (spec M3-21, R4).
//!
//! The index remembers what it was built with (the [`NORMALIZE_VERSION`],
//! the options and the Unicode versions) in `settings` under
//! [`NORMALIZE_SETTINGS_KEY`]. When any of them differs,
//! [`Store::open`](crate::Store::open) rebuilds the index before it returns.
//!
//! Snippets show normalized text, not what the sender wrote; the search UI
//! (#84) highlights the original instead. A word with an attached clitic isn't
//! found by its stem (`الكتاب` for `كتاب`): Plan §4.5 defers a trigram index.
//!
//! Arabic marks other than the harakat are kept (R1 names only U+064B to
//! U+0652; whether to remove more is open question 2 on #31): superscript
//! alef (U+0670), the Quranic marks (U+0610 to U+061A, U+06D6 to U+06ED),
//! U+0656 to U+065F, and hamza or madda on a letter they don't compose
//! with. FTS5's unicode61 tokenizer splits words at them, so a word written
//! with one, such as `الرحمٰن` or `اللّٰه`, is found by its marked form or
//! by the part before the mark, but not by its plain spelling (`الرحمن`,
//! `الله`).
//!
//! **Privacy:** `message_search` holds message text and sender names, and
//! queries, hits and snippets are personal data. Never log them at `info`
//! or above.

#[cfg(any(test, feature = "test-util"))]
pub mod corpus;
mod index;
mod normalize;
mod query;
mod words;

#[cfg(test)]
mod corpus_tests;

pub(crate) use index::{IndexMarker, ensure_current, index_merged};
pub use index::{index_body, index_message, remove_message};
pub use normalize::{
    NORMALIZE_VERSION, NormalizeOptions, Normalized, normalize_for_search, normalize_with_sources,
};
pub use query::{
    MAX_QUERY_CHARS, MAX_QUERY_TERMS, SNIPPET_END, SNIPPET_START, SearchHit, SearchQuery,
    SenderFilter, count, query_terms, search,
};
pub use words::{IndexWord, find_term, index_words, term_words};

/// The tokenizer of `messages_fts` (migration 002, spec M1-11), which
/// [`index_words`] asks: a test checks that the migration creates the
/// index with it (spec M3-21, review 2 L1).
pub(crate) const TOKENIZER: &str = "unicode61 remove_diacritics 2";

/// The `settings` key that records what the search index was built with.
pub const NORMALIZE_SETTINGS_KEY: &str = "search.normalize";
