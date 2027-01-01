//! The words the index has of normalized text, as FTS5's `unicode61`
//! tokenizer with `remove_diacritics 2` makes them (spec M3-21, D2): for
//! the highlights of a hit and the sender filter, which look for a query's
//! terms where the index found them.
//!
//! The tokenizer reads one character at a time: each is part of a word or
//! not, and folds into one character, or into nothing for the accents it
//! drops inside a word. Which characters are words, and how they fold,
//! come from SQLite's own Unicode tables, which are older than Rust's and
//! fold fewer accents than NFD would. So they are asked of the bundled
//! SQLite itself, once per character per process, through an FTS5 table in
//! a connection of its own in memory. ASCII needs no asking.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use rusqlite::{Connection, OptionalExtension};
use unicode_normalization::char::is_combining_mark;

use crate::search::query::query_terms;
use crate::search::{NormalizeOptions, TOKENIZER};

/// A word of normalized text, as the index holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexWord {
    /// The characters of the normalized text it is, by index (not bytes).
    pub chars: Range<usize>,
    /// What the index holds for it: each character folded as the tokenizer
    /// folds it.
    pub folded: String,
}

/// What the tokenizer does with a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    /// It is part of a word, as this character.
    Word(char),
    /// It continues a word, and is dropped: an accent.
    Dropped,
    /// It splits words.
    Split,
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

/// The tokenizer, asked one character at a time, and what it answered.
struct Oracle {
    conn: Option<Connection>,
    known: HashMap<char, Option<char>>,
}

impl Oracle {
    fn new() -> Self {
        let conn = Connection::open_in_memory().ok().filter(|conn| {
            conn.execute_batch(&format!(
                "CREATE VIRTUAL TABLE t USING fts5 (body, tokenize = '{TOKENIZER}');
                 CREATE VIRTUAL TABLE v USING fts5vocab (t, 'instance');"
            ))
            .is_ok()
        });
        Self {
            conn,
            known: HashMap::new(),
        }
    }

    /// The word `c` alone is, folded, or `None` when it is none. When
    /// SQLite can't be asked, Rust's tables guess, unfolded, and the guess
    /// isn't kept. A connection whose statements fail, as when memory is
    /// short, is dropped at its first failure: from then on every character
    /// is guessed, without running SQL under the lock (review 3, L4).
    fn ask(&mut self, c: char) -> Option<char> {
        if let Some(answer) = self.known.get(&c) {
            return *answer;
        }
        let asked = self.conn.as_ref().map(|conn| Self::tokenize(conn, c));
        match asked {
            Some(Ok(answer)) => {
                self.known.insert(c, answer);
                return answer;
            }
            Some(Err(_)) => self.conn = None,
            None => {}
        }
        static WARNED: AtomicBool = AtomicBool::new(false);
        if !WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "search guesses words by Rust's tables: SQLite's tokenizer can't be asked \
                 (which query words are searched, and the highlights)"
            );
        }
        Self::guess(c)
    }

    fn tokenize(conn: &Connection, c: char) -> rusqlite::Result<Option<char>> {
        conn.prepare_cached("DELETE FROM t")?.execute([])?;
        conn.prepare_cached("INSERT INTO t (rowid, body) VALUES (1, ?1)")?
            .execute([c.to_string()])?;
        let term: Option<String> = conn
            .prepare_cached("SELECT term FROM v ORDER BY offset LIMIT 1")?
            .query_row([], |row| row.get(0))
            .optional()?;
        Ok(term.and_then(|term| term.chars().next()))
    }

    /// Letters and digits, as Rust's tables say.
    fn guess(c: char) -> Option<char> {
        ((c.is_alphabetic() && !is_combining_mark(c)) || c.is_numeric()).then_some(c)
    }
}

/// What the tokenizer does with `c`.
fn token(c: char) -> Token {
    if c.is_ascii() {
        return if c.is_ascii_alphanumeric() {
            Token::Word(c.to_ascii_lowercase())
        } else {
            Token::Split
        };
    }
    static ORACLE: OnceLock<Mutex<Oracle>> = OnceLock::new();
    let oracle = ORACLE.get_or_init(|| Mutex::new(Oracle::new()));
    // A poisoned lock is recovered: the cache is only ever added to.
    let answer = oracle.lock().unwrap_or_else(PoisonError::into_inner).ask(c);
    match answer {
        Some(folded) => Token::Word(folded),
        None if is_diacritic(c) => Token::Dropped,
        None => Token::Split,
    }
}

/// The words of `normalized` (text [`normalize_for_search`] gave), as the
/// index has them, in order.
///
/// [`normalize_for_search`]: crate::search::normalize_for_search
pub fn index_words(normalized: &str) -> Vec<IndexWord> {
    let mut words = Vec::new();
    let mut current: Option<IndexWord> = None;
    for (n, c) in normalized.chars().enumerate() {
        match (token(c), current.as_mut()) {
            (Token::Word(folded), Some(word)) => {
                word.chars.end = n + 1;
                word.folded.push(folded);
            }
            (Token::Dropped, Some(word)) => word.chars.end = n + 1,
            (Token::Word(folded), None) => {
                current = Some(IndexWord {
                    chars: n..n + 1,
                    folded: folded.to_string(),
                });
            }
            (Token::Dropped | Token::Split, _) => words.extend(current.take()),
        }
    }
    words.extend(current);
    words
}

/// The terms [`search`](crate::search::search) looks for in `text`, each as
/// the folded words the index finds in a row, the last of them as a prefix
/// (FTS5 reads a term with punctuation inside, such as `555-12`, as such a
/// run). Terms without a word are left out.
pub fn term_words(text: &str, options: &NormalizeOptions) -> Vec<Vec<String>> {
    query_terms(text, options)
        .iter()
        .map(|term| {
            index_words(term)
                .into_iter()
                .map(|word| word.folded)
                .collect()
        })
        .filter(|term: &Vec<String>| !term.is_empty())
        .collect()
}

/// Where `term` is in `words`, as FTS5 matches it: each run of words that
/// are its words, the last one a prefix of its word. By index into `words`.
pub fn find_term(words: &[IndexWord], term: &[String]) -> Vec<Range<usize>> {
    let Some((last, whole)) = term.split_last() else {
        return Vec::new();
    };
    words
        .windows(term.len())
        .enumerate()
        .filter(|(_, run)| {
            run.split_last().is_some_and(|(last_word, whole_words)| {
                whole_words
                    .iter()
                    .zip(whole)
                    .all(|(word, term)| word.folded == *term)
                    && last_word.folded.starts_with(last.as_str())
            })
        })
        .map(|(at, _)| at..at + term.len())
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rusqlite::Connection;

    use super::*;
    use crate::search::normalize_for_search;

    const OPTIONS: NormalizeOptions = NormalizeOptions {
        fold_teh_marbuta: false,
    };

    fn folded(normalized: &str) -> Vec<String> {
        index_words(normalized)
            .into_iter()
            .map(|word| word.folded)
            .collect()
    }

    /// An in-memory FTS5 table with the index's tokenizer, and its vocabulary
    /// by token position.
    fn sqlite_tokenizer() -> Connection {
        let conn = Connection::open_in_memory().expect("opens");
        conn.execute_batch(&format!(
            "CREATE VIRTUAL TABLE t USING fts5 (body, tokenize = '{TOKENIZER}');
             CREATE VIRTUAL TABLE v USING fts5vocab (t, 'instance');"
        ))
        .expect("creates");
        conn
    }

    /// The tokens SQLite's tokenizer makes of `text`, in order.
    fn sqlite_words(conn: &Connection, text: &str) -> Vec<String> {
        conn.execute_batch("DELETE FROM t").expect("empties");
        conn.execute("INSERT INTO t (rowid, body) VALUES (1, ?1)", [text])
            .expect("inserts");
        conn.prepare("SELECT term FROM v ORDER BY offset")
            .expect("prepares")
            .query_map([], |row| row.get(0))
            .expect("runs")
            .collect::<Result<_, _>>()
            .expect("reads")
    }

    /// Spec M3-21 (D2): the words and their folds, at the index's splits.
    #[test]
    fn index_words_split_and_fold_as_the_tokenizer_does() {
        let cases: &[(&str, &[&str])] = &[
            ("hello world", &["hello", "world"]),
            ("café crème", &["cafe", "creme"]),
            ("a:b 555-1234", &["a", "b", "555", "1234"]),
            ("مرحبا بكم", &["مرحبا", "بكم"]),
            ("الرحم\u{0670}ن", &["الرحم", "ن"]),
            ("x\u{0301}y", &["xy"]),
            ("🅐b ⓐc", &["b", "c"]),
            ("ǡb", &["ǡb"]),
            ("a\u{1F3FD}b", &["a\u{1F3FD}b"]),
        ];
        for (text, expected) in cases {
            assert_eq!(folded(text), *expected, "{text}");
        }
    }

    /// Review 2 L2: an answer the tokenizer couldn't give is guessed, and
    /// not kept: the next call asks again.
    #[test]
    fn a_guess_is_not_kept() {
        let mut oracle = Oracle {
            conn: None,
            known: HashMap::new(),
        };
        assert_eq!(oracle.ask('é'), Some('é'), "Rust's tables guess");
        assert_eq!(oracle.ask('؟'), None);
        assert!(oracle.known.is_empty());
        let mut asked = Oracle::new();
        assert_eq!(asked.ask('é'), Some('e'), "SQLite folds it");
        assert_eq!(asked.known.get(&'é'), Some(&Some('e')));
    }

    /// Review 3 L4: a connection whose statements fail is dropped after the
    /// first failure: the calls after it guess without running SQL.
    #[test]
    fn a_failing_tokenizer_is_dropped_after_its_first_failure() {
        let mut oracle = Oracle {
            // No tables: every statement fails.
            conn: Connection::open_in_memory().ok(),
            known: HashMap::new(),
        };
        assert!(oracle.conn.is_some());
        assert_eq!(oracle.ask('é'), Some('é'), "guessed");
        assert!(oracle.conn.is_none(), "dropped");
        assert_eq!(oracle.ask('ا'), Some('ا'));
        assert!(oracle.known.is_empty());
    }

    /// Spec M3-21 (D2): a term's words match in a row, the last a prefix.
    #[test]
    fn find_term_matches_runs_of_words_with_the_last_a_prefix() {
        let words = index_words("call 555 1234 now, then 555 9");
        let at = |text: &str| -> Vec<(usize, usize)> {
            let term = term_words(text, &OPTIONS).remove(0);
            find_term(&words, &term)
                .into_iter()
                .map(|range| (range.start, range.end))
                .collect()
        };
        assert_eq!(at("555-12"), [(1, 3)]);
        assert_eq!(at("555"), [(1, 2), (5, 6)]);
        assert_eq!(at("no"), [(3, 4)]);
        assert_eq!(at("ow"), []);
    }

    /// Characters of the scripts and symbols messages have: ASCII, Latin
    /// with accents, Arabic with its marks, Persian letters, digits of both,
    /// punctuation, spaces and emoji.
    fn message_char() -> impl Strategy<Value = char> {
        prop_oneof![
            (0x20_u32..0x7F).prop_map(|c| char::from_u32(c).unwrap_or(' ')),
            (0xC0_u32..0x250).prop_map(|c| char::from_u32(c).unwrap_or(' ')),
            (0x300_u32..0x370).prop_map(|c| char::from_u32(c).unwrap_or(' ')),
            (0x600_u32..0x700).prop_map(|c| char::from_u32(c).unwrap_or(' ')),
            proptest::sample::select(vec![
                ' ',
                '\n',
                '\u{200C}',
                '\u{200D}',
                '\u{200F}',
                '\u{2019}',
                '\u{2026}',
                '\u{060C}',
                '\u{061F}',
                '\u{06F1}',
                '\u{0661}',
                '😀',
                '👍',
                '\u{FE0F}',
                '\u{24B6}',
                '\u{1F150}',
                '\u{1F170}',
                '\u{E000}',
                '中',
                '文',
            ]),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Review M1 (spec M3-21, D2): on normalized text, mostly of the
        /// characters messages have, `index_words` makes the words SQLite's
        /// own tokenizer makes, in the same order.
        #[test]
        fn prop_index_words_are_the_tokenizers_words(
            chars in proptest::collection::vec(
                prop_oneof![4 => message_char(), 1 => any::<char>()],
                0..40,
            ),
        ) {
            let conn = sqlite_tokenizer();
            let text: String = chars.into_iter().collect();
            let normalized = normalize_for_search(&text, &OPTIONS);
            prop_assert_eq!(folded(&normalized), sqlite_words(&conn, &normalized));
        }
    }
}
