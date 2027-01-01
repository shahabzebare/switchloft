//! Search (spec M3-21): the snippets and their highlights on their own, and
//! pages read from a real `store.db`, among them the store's fixed-seed 10k
//! corpus (AC1, AC3). Nothing sleeps, and nothing goes over the network.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use switchloft_media::cache::MediaCache;
use switchloft_store::Store;
use switchloft_store::repo::chats::{self as chats_repo, Chat};
use switchloft_store::repo::messages::{Message, MessagePk};
use switchloft_store::repo::servers::{self as servers_repo, Server};
use switchloft_store::repo::sessions::{self as sessions_repo, Session};
use switchloft_store::search::corpus::{self, Corpus, Tag};
use switchloft_store::search::index_message;
use waha_types::{Engine, MessageId, SessionStatus, Tier};

use super::*;
use crate::app::{App, Keys};
use crate::caps::Caps;

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-search-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const OPTIONS: NormalizeOptions = NormalizeOptions {
    fold_teh_marbuta: false,
};

// ---- Snippets and highlights (R4) --------------------------------------------

/// The snippet of `body` for the query `text`.
fn snip(body: &str, text: &str) -> Snippet {
    snippet(body, &term_words(text, &OPTIONS), &OPTIONS)
}

/// The highlighted parts of a snippet's text, cut at their UTF-16 offsets
/// as Dart cuts them.
fn highlighted(snippet: &Snippet) -> Vec<String> {
    let units: Vec<u16> = snippet.text.encode_utf16().collect();
    snippet
        .highlights
        .iter()
        .map(|h| {
            let part = units
                .get(h.start as usize..h.end as usize)
                .unwrap_or_else(|| panic!("{h:?} is within {:?}", snippet.text));
            String::from_utf16(part).expect("cut at char boundaries")
        })
        .collect()
}

/// AC2: on Arabic text with harakat, the highlight is the whole word the
/// sender wrote, its harakat, shadda and tanween included.
#[test]
fn highlights_on_arabic_with_harakat_point_at_the_original_word() {
    let body = "قال مُحَمَّدٌ: أهلاً وسهلاً";
    let snippet = snip(body, "محمد");
    assert_eq!(snippet.text, body);
    assert_eq!(highlighted(&snippet), ["مُحَمَّدٌ"]);
    // The offsets are UTF-16 code units into the text.
    assert_eq!(snippet.highlights, [Highlight { start: 4, end: 13 }]);

    let snippet = snip("رأيت مُحَمَّد اليوم ثم مُحَمَّدًا", "مُحَمَّد");
    assert_eq!(highlighted(&snippet), ["مُحَمَّد", "مُحَمَّدًا"]);
}

/// AC1, R4: each Arabic fold of the index is highlighted as written.
#[test]
fn highlights_follow_each_arabic_fold_back_to_the_original() {
    let cases: &[(&str, &str, &[&str])] = &[
        ("سلّم على الجميع", "علي", &["على"]),
        ("قال عليّ نعم", "علي", &["عليّ"]),
        ("اتصل أحمد مساءً", "احمد", &["أحمد"]),
        ("اتصل احمد مساءً", "أحمد", &["احمد"]),
        ("هذا کتاب جديد", "كتاب", &["کتاب"]),
        ("مـرحبا يا شباب", "مرحبا", &["مـرحبا"]),
        ("مر\u{200C}حبا صديقي", "مرحبا", &["مر\u{200C}حبا"]),
        ("قال مرحباً", "مرح", &["مرحباً"]),
    ];
    for (body, query, expected) in cases {
        let snippet = snip(body, query);
        assert_eq!(snippet.text, *body, "{query}");
        assert_eq!(highlighted(&snippet), *expected, "{query} in {body}");
    }
}

/// AC1, R2: Latin is matched whatever its case and accents, and the last
/// word as a prefix; the highlight is the whole word.
#[test]
fn highlights_latin_words_across_case_accents_and_prefixes() {
    assert_eq!(highlighted(&snip("Meet me at the Café", "cafe")), ["Café"]);
    assert_eq!(highlighted(&snip("CAFÉ closed today", "café")), ["CAFÉ"]);
    assert_eq!(
        highlighted(&snip("The INVOICE and the Invoices", "invoice")),
        ["INVOICE", "Invoices"]
    );
    assert_eq!(
        highlighted(&snip("an invitation", "invo")),
        Vec::<String>::new()
    );
    assert_eq!(
        highlighted(&snip("mobile phone and telephone", "pho")),
        ["phone"],
        "words it starts, not words it is inside"
    );
}

/// R2: every term is highlighted, wherever it is, each match once.
#[test]
fn highlights_every_match_of_every_term() {
    let snippet = snip("red apple, green apple and a red pepper", "apple red");
    assert_eq!(highlighted(&snippet), ["red", "apple", "apple", "red"]);
    // A term with punctuation inside matches the words in a row, as FTS5
    // reads it: one highlight over both.
    let snippet = snip("call 555-1234 now", "555-12");
    assert_eq!(highlighted(&snippet), ["555-1234"]);
}

/// R4: the offsets count UTF-16 code units, so an emoji before a match
/// counts two.
#[test]
fn highlight_offsets_are_utf16_code_units() {
    let snippet = snip("😀 hello 😀 world", "world");
    assert_eq!(snippet.highlights, [Highlight { start: 12, end: 17 }]);
    assert_eq!(highlighted(&snippet), ["world"]);
}

/// R4: a long body is cut to about 12 words around the first match, with
/// `…` where it was cut.
#[test]
fn a_long_body_is_cut_around_the_first_match() {
    let words: Vec<String> = (0..40).map(|n| format!("w{n}")).collect();
    let snippet = snip(&words.join(" "), "w30");
    assert!(snippet.text.starts_with('…'), "{:?}", snippet.text);
    assert!(snippet.text.ends_with('…'), "{:?}", snippet.text);
    let shown: Vec<&str> = snippet.text.trim_matches('…').split(' ').collect();
    assert_eq!(shown.len(), SNIPPET_WORDS, "{:?}", snippet.text);
    assert_eq!(shown[0], "w27", "three words before the match");
    assert_eq!(highlighted(&snippet), ["w30"]);

    // Near the start, nothing is cut before it. "w1" is a prefix of w10
    // and w11 too, which the window shows.
    let snippet = snip(&words.join(" "), "w1");
    assert!(!snippet.text.starts_with('…'));
    assert!(snippet.text.starts_with("w0 w1 "));
    assert_eq!(highlighted(&snippet), ["w1", "w10", "w11"]);
    // Near the end, the window reaches back so it still has 12 words.
    let snippet = snip(&words.join(" "), "w39");
    assert!(!snippet.text.ends_with('…'));
    assert_eq!(
        snippet.text.trim_start_matches('…').split(' ').count(),
        SNIPPET_WORDS
    );
}

/// R4: a body with few spaces, such as a link, is cut to a number of
/// characters around the first match.
#[test]
fn a_body_without_spaces_is_cut_to_characters_around_the_match() {
    let body = format!("{}needle{}", "x/".repeat(200), "/y".repeat(200));
    let snippet = snip(&body, "needle");
    assert!(
        snippet.text.chars().count() <= SNIPPET_CHARS + 2,
        "{}",
        snippet.text.len()
    );
    assert!(snippet.text.starts_with('…') && snippet.text.ends_with('…'));
    assert_eq!(highlighted(&snippet), ["needle"]);
}

/// Review 2 L4: a cut to characters takes at most a few marks after it, so
/// a letter with thousands of marks gives a snippet of bounded length.
#[test]
fn a_cut_takes_a_bounded_number_of_marks() {
    let body = format!("a{}", "\u{0301}".repeat(60_000));
    for query in ["a", "zzz"] {
        let snippet = snip(&body, query);
        assert!(
            snippet.text.chars().count() <= SNIPPET_CHARS + MAX_JOINED + 2,
            "{query}: {} chars",
            snippet.text.chars().count()
        );
        let units = u32::try_from(snippet.text.encode_utf16().count()).expect("fits");
        assert!(snippet.highlights.iter().all(|h| h.end <= units));
    }
}

/// R4: white space runs show as one space; the rest is as written.
#[test]
fn white_space_runs_show_as_one_space() {
    let snippet = snip("Hello\n\n  there,\tfriend", "friend");
    assert_eq!(snippet.text, "Hello there, friend");
    assert_eq!(highlighted(&snippet), ["friend"]);
}

/// R4: a hit that matched by its sender's name only shows the start of its
/// body, with nothing highlighted; a hit without a body shows nothing.
#[test]
fn a_body_without_a_match_shows_its_start_unhighlighted() {
    let words: Vec<String> = (0..20).map(|n| format!("w{n}")).collect();
    let snippet = snip(&words.join(" "), "layla");
    assert!(snippet.highlights.is_empty());
    assert!(snippet.text.starts_with("w0 w1"));
    assert!(snippet.text.ends_with('…'));
    assert_eq!(snip("", "layla"), Snippet::default());
    assert_eq!(
        snip("hello", "\" * ("),
        Snippet {
            text: "hello".to_owned(),
            highlights: vec![]
        }
    );
}

/// Characters that stress the snippet: Arabic letters and marks, tatweel,
/// ZWNJ and ZWJ, white space, emoji and accented Latin.
const PIECES: &[&str] = &[
    "a",
    "b",
    "é",
    "E\u{0301}",
    "ß",
    " ",
    "\n",
    "\t",
    "ا",
    "أ",
    "ل",
    "م",
    "\u{064E}",
    "\u{0651}",
    "\u{0640}",
    "\u{200C}",
    "\u{200D}",
    "\u{0670}",
    "😀",
    "👍🏽",
    "\u{FE0F}",
    "-",
    "\"",
    "*",
    "(",
    "ﻻ",
    "1",
    "٣",
];

/// The pieces of a body with few spaces, such as a long link: for the cut
/// to characters.
const DENSE: &[&str] = &[
    "a", "é", "ا", "\u{064E}", "/", "-", "😀", "\u{200D}", "1", "ﻻ",
];

/// Whether the folded words of `part` start with `term`'s, the last a
/// prefix, as the index matches.
fn starts_with_term(part: &str, term: &[String]) -> bool {
    let words: Vec<String> = switchloft_store::search::index_words(
        &switchloft_store::search::normalize_for_search(part, &OPTIONS),
    )
    .into_iter()
    .map(|word| word.folded)
    .collect();
    match term.split_last() {
        Some((last, whole)) => {
            words.len() >= term.len()
                && words.iter().zip(whole).all(|(word, term)| word == term)
                && words[term.len() - 1].starts_with(last.as_str())
        }
        None => false,
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]

    /// R4 (review M2): for any body and query, long or with few spaces, the
    /// snippet is the body's text, each white space run one space, with
    /// `…` where it was cut; its highlights are in order, apart, not empty
    /// and within its text, each cuts it at characters (no half of a
    /// surrogate pair), and each one that the window didn't cut starts
    /// with a query term, as the index folds them.
    #[test]
    fn prop_snippet_highlights_are_ordered_and_within_the_text(
        body in proptest::prop_oneof![
            proptest::collection::vec(proptest::sample::select(PIECES), 0..400),
            proptest::collection::vec(proptest::sample::select(DENSE), 150..400),
        ],
        query in proptest::collection::vec(proptest::sample::select(PIECES), 0..6),
    ) {
        let body = body.concat();
        let query = query.concat();
        let snippet = snip(&body, &query);
        let units: Vec<u16> = snippet.text.encode_utf16().collect();
        let cut_before = snippet.text.starts_with('…');
        let cut_after = snippet.text.ends_with('…') && snippet.text.chars().count() > 1;
        let terms = term_words(&query, &OPTIONS);
        let mut last_end = 0;
        for h in &snippet.highlights {
            proptest::prop_assert!(h.start < h.end);
            proptest::prop_assert!(h.start >= last_end);
            proptest::prop_assert!((h.end as usize) <= units.len());
            let part = String::from_utf16(&units[h.start as usize..h.end as usize]);
            proptest::prop_assert!(part.is_ok());
            let part = part.unwrap_or_default();
            let at_a_cut = (cut_before && h.start == 1)
                || (cut_after && h.end as usize == units.len() - 1);
            if !at_a_cut {
                proptest::prop_assert!(
                    terms.iter().any(|term| starts_with_term(&part, term)),
                    "{part:?} starts with none of {terms:?}"
                );
            }
            last_end = h.end;
        }
        let collapsed = body.split_whitespace().collect::<Vec<_>>().join(" ");
        let inner = snippet.text.strip_prefix('…').unwrap_or(&snippet.text);
        let inner = if cut_after { inner.strip_suffix('…').unwrap_or(inner) } else { inner };
        proptest::prop_assert!(collapsed.contains(inner), "{inner:?} isn't of the body");
        proptest::prop_assert!(snippet.text.chars().count() <= SNIPPET_CHARS.max(collapsed.chars().count()) + 2);
    }
}

// ---- Pages from a store -------------------------------------------------------

fn server(n: u8) -> Server {
    Server {
        id: corpus::server_id(n),
        name: format!("Server {n}"),
        base_url: format!("http://localhost:{}", 3000 + u16::from(n)),
        engine: Engine::Unknown,
        version: None,
        tier: Tier::Unknown,
        worker_id: None,
        key_ref: None,
        key_scope: None,
        tls_mode: None,
        insecure_http: false,
        ssh_profile_id: None,
        last_seen_at: None,
    }
}

fn session(key: SessionKey) -> Session {
    Session {
        key,
        status: SessionStatus::Stopped,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
        me_pushname: None,
        metadata_json: None,
        config_json: None,
        config_hash: None,
        color: None,
        last_activity_at: None,
        me_jid: None,
        assigned_worker: None,
        me_restrictions_json: None,
    }
}

fn chat_row(session: &SessionKey, chat_id: &ChatId, name: &str) -> Chat {
    Chat {
        session: session.clone(),
        chat_id: chat_id.clone(),
        name: Some(name.to_owned()),
        avatar_media: None,
        last_msg_pk: None,
        last_ts: 0,
        unread: 0,
        unread_mentions: 0,
        archived: false,
        pinned: false,
        muted_until: None,
        draft: None,
        raw_json: None,
    }
}

fn contact(number: &str) -> ChatId {
    ChatId::parse(&format!("{number}@c.us")).expect("a valid id")
}

fn text(
    session: &SessionKey,
    chat: &ChatId,
    id: &str,
    sender: Option<&ChatId>,
    ts: i64,
    body: &str,
) -> Message {
    Message {
        session: session.clone(),
        chat_id: chat.clone(),
        id: MessageId::parse(id).expect("a valid message id"),
        temp_id: None,
        sender_id: sender.cloned(),
        ts,
        kind: "text".to_owned(),
        body: Some(body.to_owned()),
        has_media: false,
        media_hash: None,
        quoted_msg_id: None,
        quoted_body: None,
        ack: None,
        edited_at: None,
        revoked: false,
        source: None,
        extra_json: None,
        raw_json: None,
    }
}

/// A store, and what the names are read with.
struct Fixture {
    _dir: TempDir,
    store: Store,
    media: MediaLookup,
}

impl Fixture {
    async fn new() -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let media = MediaLookup::new(MediaCache::new(dir.0.join("cache")), Arc::new(Caps::new()));
        Self {
            _dir: dir,
            store,
            media,
        }
    }

    async fn page(&self, query: SearchQuery) -> SearchPage {
        let media = self.media.clone();
        self.store
            .read(move |conn| page(conn, &media, &query))
            .await
            .expect("searches")
    }

    /// Every hit of `query`, page after page, and the first page's total.
    async fn walk(&self, mut query: SearchQuery) -> (Vec<SearchHit>, Option<u32>) {
        let mut hits = Vec::new();
        let first = self.page(query.clone()).await;
        let total = first.total;
        let mut page = first;
        loop {
            assert!(page.items.len() <= query.limit.max(1) as usize);
            hits.extend(page.items);
            match page.next {
                Some(next) => {
                    query.cursor = Some(next);
                    page = self.page(query.clone()).await;
                    assert_eq!(page.total, None, "only the first page counts");
                }
                None => return (hits, total),
            }
        }
    }
}

fn query(text: &str, limit: u32) -> SearchQuery {
    SearchQuery {
        text: text.to_owned(),
        limit,
        ..SearchQuery::default()
    }
}

/// The store's 10k corpus, and its row ids by message id.
async fn corpus_fixture() -> (Fixture, Corpus) {
    let fixture = Fixture::new().await;
    let corpus = corpus::build(&fixture.store).await.expect("builds");
    (fixture, corpus)
}

/// The row ids of hits, by reading each hit's message back.
async fn pks_of(fixture: &Fixture, hits: &[SearchHit]) -> BTreeSet<MessagePk> {
    let refs: Vec<MessageRef> = hits.iter().map(|hit| hit.msg.clone()).collect();
    fixture
        .store
        .read(move |conn| {
            refs.iter()
                .map(|msg| {
                    messages::get(conn, &msg.session, &msg.id)
                        .map(|row| row.expect("the hit is stored").pk)
                })
                .collect()
        })
        .await
        .expect("reads")
}

/// AC1 (R2, R4) on the 10k corpus: each Arabic fold, English case and a
/// prefix find the planted rows, and each planted row's highlights are the
/// words as they were written.
#[tokio::test]
async fn corpus_finds_and_highlights_each_arabic_fold_case_and_prefix() {
    let (fixture, corpus) = corpus_fixture().await;
    let cases: &[(&str, &[Tag], &[&str])] = &[
        ("علي", &[Tag::Ali], &["على", "عليّ"]),
        ("احمد", &[Tag::Ahmad], &["أحمد"]),
        ("كتاب", &[Tag::Kitab], &["کتاب", "كتابا"]),
        (
            "مرحبا",
            &[Tag::Marhaba, Tag::MarhabaZwnj],
            &["مرحبا", "مـرحبا", "مرحباً", "مر\u{200C}حبا", "مرح\u{200C}با"],
        ),
        (
            "INVOICE",
            &[Tag::Invoice],
            &["INVOICE", "invoice", "Invoices"],
        ),
        ("invo", &[Tag::Invoice], &["INVOICE", "invoice", "Invoices"]),
        ("cafe", &[Tag::Cafe], &["Café", "CAFÉ"]),
    ];
    for (text, tags, forms) in cases {
        let (hits, total) = fixture.walk(query(text, 100)).await;
        let found = pks_of(&fixture, &hits).await;
        let planted = corpus.pks(tags);
        assert!(!planted.is_empty(), "{text}");
        assert!(
            found.is_superset(&planted),
            "{text}: every planted row is found"
        );
        assert_eq!(
            total,
            Some(u32::try_from(hits.len().min(1000)).expect("fits")),
            "{text}"
        );
        let mut seen = HashSet::new();
        for hit in &hits {
            let words = highlighted(&hit.snippet);
            assert!(
                !words.is_empty(),
                "{text}: {:?} has a highlight",
                hit.snippet.text
            );
            for word in words {
                // As the index folds them.
                let folded = term_words(&word, &OPTIONS).concat().concat();
                let term = term_words(text, &OPTIONS).concat().concat();
                assert!(folded.starts_with(&term), "{text}: {word}");
                seen.insert(word);
            }
        }
        for form in *forms {
            assert!(
                seen.contains(*form),
                "{text}: {form} is highlighted as written"
            );
        }
    }
    // The near misses stay out.
    let (hits, _) = fixture.walk(query("invo", 100)).await;
    assert!(
        hits.iter()
            .all(|hit| !hit.snippet.text.contains("invitation"))
    );
    let (hits, _) = fixture.walk(query("محمد", 100)).await;
    assert_eq!(pks_of(&fixture, &hits).await, corpus.pks(&[Tag::Muhammad]));
}

/// AC3 (R1, R3) on the 10k corpus: the session, chat, sender and date
/// filters each narrow the hits; paging visits each hit once, newest first;
/// the total comes with the first page, capped.
#[tokio::test]
async fn corpus_filters_narrow_and_paging_returns_each_hit_once() {
    let (fixture, corpus) = corpus_fixture().await;
    let marhaba = corpus.pks(&[
        Tag::Marhaba,
        Tag::MarhabaZwnj,
        Tag::MarhabaWork,
        Tag::MarhabaSecond,
    ]);
    let (all, total) = fixture.walk(query("مرح", 7)).await;
    assert_eq!(pks_of(&fixture, &all).await, marhaba);
    assert_eq!(all.len(), marhaba.len(), "each hit once");
    assert_eq!(total, Some(u32::try_from(marhaba.len()).expect("fits")));
    assert!(
        all.windows(2).all(|pair| pair[0].ts >= pair[1].ts),
        "newest first"
    );

    let narrowed = |what: &str, hits: &[SearchHit], expected: usize| {
        assert_eq!(hits.len(), expected, "{what}");
        assert!(hits.len() < all.len(), "{what} narrows");
    };
    let (in_sessions, _) = fixture
        .walk(SearchQuery {
            sessions: vec![corpus.work.clone(), corpus.second.clone()],
            ..query("مرح", 7)
        })
        .await;
    narrowed(
        "sessions",
        &in_sessions,
        corpus.pks(&[Tag::MarhabaWork, Tag::MarhabaSecond]).len(),
    );
    assert!(
        in_sessions
            .iter()
            .all(|hit| hit.session_name == "work" || hit.session_name == "default")
    );

    let (in_chat, total) = fixture
        .walk(SearchQuery {
            chat: Some(ChatRef {
                session: corpus.second.clone(),
                chat_id: corpus::elsewhere(),
            }),
            ..query("مرح", 7)
        })
        .await;
    narrowed("chat", &in_chat, corpus.pks(&[Tag::MarhabaSecond]).len());
    assert_eq!(total, Some(4));
    assert!(
        in_chat
            .iter()
            .all(|hit| hit.chat.chat_id == corpus::elsewhere())
    );

    // The chat's session must be one of the sessions, when they are set.
    let (none, total) = fixture
        .walk(SearchQuery {
            sessions: vec![corpus.main.clone()],
            chat: Some(ChatRef {
                session: corpus.second.clone(),
                chat_id: corpus::elsewhere(),
            }),
            ..query("مرح", 7)
        })
        .await;
    assert_eq!((none.len(), total), (0, Some(0)));

    // Sender 2 is ليلى حسن, with the id 15550000002@c.us: the app names
    // her by her direct chat (review 2, M2: not by the index's names).
    let main = corpus.main.clone();
    fixture
        .store
        .write(move |conn| {
            chats_repo::upsert(conn, &chat_row(&main, &corpus::sender_id(2), "ليلى حسن")).map(drop)
        })
        .await
        .expect("stores");
    let (by_name, _) = fixture
        .walk(SearchQuery {
            sender: Some("ليلى".to_owned()),
            ..query("مرح", 7)
        })
        .await;
    let (by_id, _) = fixture
        .walk(SearchQuery {
            sender: Some(corpus::sender_id(2).to_string()),
            ..query("مرح", 7)
        })
        .await;
    assert!(!by_name.is_empty());
    narrowed("sender", &by_name, by_id.len());
    // Named in the main session; in the work session, where no chat names
    // her, she is her number.
    for hit in &by_name {
        let expected = if hit.msg.session == corpus.main {
            "ليلى حسن"
        } else {
            "+15550000002"
        };
        assert_eq!(hit.sender_name.as_deref(), Some(expected));
    }
    assert!(by_name.iter().any(|hit| hit.msg.session == corpus.main));

    let from = corpus::BASE_TS + 60_000;
    let to = corpus::BASE_TS + 120_000;
    let (dated, _) = fixture
        .walk(SearchQuery {
            from_ts: Some(from),
            to_ts: Some(to),
            ..query("مرح", 7)
        })
        .await;
    assert!(!dated.is_empty());
    narrowed(
        "dates",
        &dated,
        all.iter()
            .filter(|hit| (from..=to).contains(&hit.ts))
            .count(),
    );

    // The cap: "t" starts thousands of the filler's words.
    let first = fixture.page(query("t", 20)).await;
    assert_eq!(first.total, Some(TOTAL_CAP));
    assert_eq!(first.items.len(), 20);
}

/// AC3 (R3): a revoked message is never found.
#[tokio::test]
async fn a_revoked_message_is_not_returned() {
    let fixture = Fixture::new().await;
    let key = SessionKey {
        server: corpus::server_id(1),
        name: "default".to_owned(),
    };
    let chat = contact("15550001111");
    let secret = text(
        &key,
        &chat,
        "false_15550001111@c.us_S",
        Some(&chat),
        2,
        "the secret plan",
    );
    let kept = text(
        &key,
        &chat,
        "false_15550001111@c.us_K",
        Some(&chat),
        1,
        "the plan",
    );
    {
        let (key, secret, kept) = (key.clone(), secret.clone(), kept.clone());
        fixture
            .store
            .write(move |conn| {
                servers_repo::insert(conn, &server(1))?;
                sessions_repo::upsert(conn, &session(key))?;
                for message in [&secret, &kept] {
                    let pk = messages::upsert(conn, message)?;
                    index_message(conn, pk, message.body.as_deref(), None)?;
                }
                Ok(())
            })
            .await
            .expect("stores");
    }
    assert_eq!(fixture.page(query("plan", 10)).await.items.len(), 2);
    fixture
        .store
        .write(move |conn| {
            messages::upsert(
                conn,
                &Message {
                    revoked: true,
                    ..secret
                },
            )
            .map(drop)
        })
        .await
        .expect("revokes");
    let page = fixture.page(query("plan", 10)).await;
    assert_eq!(page.total, Some(1));
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].msg.id, kept.id);
    assert!(fixture.page(query("secret", 10)).await.items.is_empty());
}

/// R4: a hit names its chat as the inbox does, its session and its color,
/// and its sender as the thread does: the account for its own.
#[tokio::test]
async fn a_hit_names_its_chat_session_color_and_sender() {
    let fixture = Fixture::new().await;
    let key = SessionKey {
        server: corpus::server_id(1),
        name: "office".to_owned(),
    };
    let group = ChatId::parse("120363000000000009@g.us").expect("valid");
    let layla = contact("15550002222");
    let stranger = contact("15550003333");
    let me = contact("15559999999");
    let messages_ = [
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_A_15550002222@c.us",
            Some(&layla),
            1,
            "lunch at one",
        ),
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_B_15550003333@c.us",
            Some(&stranger),
            2,
            "lunch at two",
        ),
        text(
            &key,
            &group,
            "true_120363000000000009@g.us_C",
            Some(&me),
            3,
            "lunch at three",
        ),
        text(
            &key,
            &contact("15550004444"),
            "false_15550004444@c.us_D",
            Some(&contact("15550004444")),
            4,
            "lunch at four",
        ),
    ];
    {
        let key = key.clone();
        let (group, layla) = (group.clone(), layla.clone());
        fixture
            .store
            .write(move |conn| {
                servers_repo::insert(conn, &server(1))?;
                sessions_repo::upsert(
                    conn,
                    &Session {
                        color: Some(3),
                        me_id: Some(ChatId::parse("15559999999@c.us").expect("valid")),
                        me_pushname: Some("Sam".to_owned()),
                        ..session(key.clone())
                    },
                )?;
                chats_repo::upsert(conn, &chat_row(&key, &group, "Family"))?;
                chats_repo::upsert(conn, &chat_row(&key, &layla, "Layla"))?;
                for message in &messages_ {
                    let pk = messages::upsert(conn, message)?;
                    index_message(conn, pk, message.body.as_deref(), None)?;
                }
                Ok(())
            })
            .await
            .expect("stores");
    }
    let page = fixture.page(query("lunch", 10)).await;
    type Described<'h> = (&'h str, &'h str, Option<u8>, Option<&'h str>, i64);
    let described: Vec<Described<'_>> = page
        .items
        .iter()
        .map(|hit| {
            (
                hit.chat_name.as_str(),
                hit.session_name.as_str(),
                hit.session_color,
                hit.sender_name.as_deref(),
                hit.ts,
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("+15550004444", "office", Some(3), Some("+15550004444"), 4),
            ("Family", "office", Some(3), Some("Sam"), 3),
            ("Family", "office", Some(3), Some("+15550003333"), 2),
            ("Family", "office", Some(3), Some("Layla"), 1),
        ]
    );
    let hit = &page.items[3];
    assert_eq!(
        hit.chat,
        ChatRef {
            session: key.clone(),
            chat_id: group
        }
    );
    assert_eq!(hit.msg.session, key);
    assert_eq!(highlighted(&hit.snippet), ["lunch"]);
}

/// D2: the query and the highlights are normalized with the store's
/// options, the ones its index was built with: with teh marbuta folding on,
/// `مدرسه` finds and highlights `مدرسة`; off, it finds nothing.
#[tokio::test]
async fn the_store_options_normalize_the_query_and_the_highlights() {
    for fold_teh_marbuta in [false, true] {
        let dir = TempDir::new();
        let options = switchloft_store::StoreOptions {
            search: NormalizeOptions { fold_teh_marbuta },
            ..switchloft_store::StoreOptions::default()
        };
        let store = Store::open_with(&dir.0, options).await.expect("opens");
        let key = SessionKey {
            server: corpus::server_id(1),
            name: "default".to_owned(),
        };
        let chat = contact("15550001111");
        let message = text(
            &key,
            &chat,
            "false_15550001111@c.us_M",
            Some(&chat),
            1,
            "في المدرسة اليوم",
        );
        store
            .write(move |conn| {
                servers_repo::insert(conn, &server(1))?;
                sessions_repo::upsert(conn, &session(key))?;
                let pk = messages::upsert(conn, &message)?;
                index_message(conn, pk, message.body.as_deref(), None)
            })
            .await
            .expect("stores");
        let media = MediaLookup::new(MediaCache::new(dir.0.join("cache")), Arc::new(Caps::new()));
        let found = store
            .read(move |conn| page(conn, &media, &query("المدرسه", 10)))
            .await
            .expect("searches");
        if fold_teh_marbuta {
            assert_eq!(found.items.len(), 1);
            assert_eq!(highlighted(&found.items[0].snippet), ["المدرسة"]);
        } else {
            assert!(found.items.is_empty());
        }
    }
}

/// A group where Layla (a named direct chat, and once by her `@lid` before
/// the alias was known), Omar (no name) and the account (Sam) each said
/// "lunch", stored as ingest stores them: bodies indexed, no sender names.
struct Senders {
    fixture: Fixture,
    layla: MessageId,
    layla_lid: MessageId,
    omar: MessageId,
    own: MessageId,
    /// From an unnamed `@lid` without an alias, which the app shows as its
    /// bare number.
    stranger: MessageId,
    /// From Zed, whose name is indexed with the message but who has no
    /// named chat.
    zed: MessageId,
}

async fn senders() -> Senders {
    let fixture = Fixture::new().await;
    let key = SessionKey {
        server: corpus::server_id(1),
        name: "default".to_owned(),
    };
    let group = ChatId::parse("120363000000000009@g.us").expect("valid");
    let layla = contact("15550002222");
    let layla_lid = ChatId::parse("99887766@lid").expect("valid");
    let omar = contact("15550003333");
    let me = contact("15559999999");
    let stranger = ChatId::parse("55443322@lid").expect("valid");
    let rows = [
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_A_15550002222@c.us",
            Some(&layla),
            4,
            "lunch at one",
        ),
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_B_99887766@lid",
            Some(&layla_lid),
            3,
            "lunch at two",
        ),
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_C_15550003333@c.us",
            Some(&omar),
            2,
            "lunch at three",
        ),
        text(
            &key,
            &group,
            "true_120363000000000009@g.us_D",
            Some(&me),
            1,
            "lunch at four",
        ),
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_E_55443322@lid",
            Some(&stranger),
            0,
            "lunch at five",
        ),
        text(
            &key,
            &group,
            "false_120363000000000009@g.us_F_15550004444@c.us",
            Some(&contact("15550004444")),
            -1,
            "lunch at six",
        ),
    ];
    let ids = rows.clone().map(|row| row.id);
    {
        let (key, layla, layla_lid) = (key.clone(), layla.clone(), layla_lid.clone());
        fixture
            .store
            .write(move |conn| {
                servers_repo::insert(conn, &server(1))?;
                sessions_repo::upsert(
                    conn,
                    &Session {
                        me_id: Some(me.clone()),
                        me_pushname: Some("Sam".to_owned()),
                        ..session(key.clone())
                    },
                )?;
                chats_repo::upsert(conn, &chat_row(&key, &layla, "Layla Hassan"))?;
                for row in &rows {
                    let pk = messages::upsert(conn, row)?;
                    if row.body.as_deref() == Some("lunch at six") {
                        // A name in the index, as #256 may index them.
                        index_message(conn, pk, row.body.as_deref(), Some("Zed Quill"))?;
                    } else {
                        switchloft_store::search::index_body(conn, pk, row.body.as_deref())?;
                    }
                }
                switchloft_store::repo::aliases::upsert(conn, &key, &layla_lid, &layla)
            })
            .await
            .expect("stores");
    }
    let [layla, layla_lid, omar, own, stranger, zed] = ids;
    Senders {
        fixture,
        layla,
        layla_lid,
        omar,
        own,
        stranger,
        zed,
    }
}

impl Senders {
    /// The messages "lunch" finds from `sender`, newest first.
    async fn from(&self, sender: &str) -> Vec<MessageId> {
        let page = self
            .fixture
            .page(SearchQuery {
                sender: Some(sender.to_owned()),
                ..query("lunch", 10)
            })
            .await;
        page.items.into_iter().map(|hit| hit.msg.id).collect()
    }
}

/// R5, review H1: the sender filter finds a person by the name the app
/// shows for them (their direct chat's name, the account's own name), by
/// words that start it, with no sender name indexed, as ingest stores
/// messages; and by their phone number as typed.
#[tokio::test]
async fn the_sender_filter_finds_people_by_the_name_the_app_shows() {
    let s = senders().await;
    assert_eq!(s.from("lay").await, [s.layla.clone(), s.layla_lid.clone()]);
    assert_eq!(
        s.from("HASSAN").await,
        [s.layla.clone(), s.layla_lid.clone()]
    );
    assert_eq!(
        s.from("layla hass").await,
        [s.layla.clone(), s.layla_lid.clone()]
    );
    assert_eq!(
        s.from("sam").await,
        std::slice::from_ref(&s.own),
        "the account's own"
    );
    assert_eq!(
        s.from("+1 555 000-3333").await,
        std::slice::from_ref(&s.omar),
        "a phone number"
    );
    assert_eq!(s.from("15550003333").await, std::slice::from_ref(&s.omar));
    assert_eq!(s.from("nobody").await, Vec::<MessageId>::new());
    let all = [
        s.layla.clone(),
        s.layla_lid.clone(),
        s.omar.clone(),
        s.own.clone(),
        s.stranger.clone(),
        s.zed.clone(),
    ];
    assert_eq!(s.from("  ").await, all, "an empty sender is no filter");
    assert_eq!(s.from("layla omar").await, Vec::<MessageId>::new());
}

/// Review 2 M1: an unnamed `@lid` without an alias, which the app shows as
/// its bare number, is found by that number as typed.
#[tokio::test]
async fn the_sender_filter_finds_an_unnamed_lid_by_the_number_the_app_shows() {
    let s = senders().await;
    assert_eq!(s.from("55443322").await, std::slice::from_ref(&s.stranger));
    assert_eq!(
        s.from("55443322@lid").await,
        std::slice::from_ref(&s.stranger)
    );
    // With a "+" it is a phone number, as the app shows a `@c.us` id.
    assert_eq!(s.from("+55443322").await, Vec::<MessageId>::new());
}

/// Review 2 M2: until #256 indexes sender names, the sender filter looks
/// only at what the app shows; a name in the index alone doesn't count.
#[tokio::test]
async fn the_sender_filter_leaves_indexed_sender_names_alone() {
    let s = senders().await;
    assert_eq!(s.from("zed").await, Vec::<MessageId>::new());
    assert_eq!(
        s.from("+1 555 000 4444").await,
        std::slice::from_ref(&s.zed)
    );
}

/// Review 3 H1: a search over every session links the aliases of a session
/// whose row is gone while its cache is kept (a session removed from the
/// server's list): its messages are still found, and so is their sender by
/// any of their ids.
#[tokio::test]
async fn a_search_of_every_session_links_the_aliases_of_a_removed_session() {
    let s = senders().await;
    let gone = SessionKey {
        server: corpus::server_id(1),
        name: "gone".to_owned(),
    };
    let lid = ChatId::parse("111@lid").expect("valid");
    let chat = ChatId::parse("120363000000000010@g.us").expect("valid");
    let message = text(
        &gone,
        &chat,
        "false_120363000000000010@g.us_G_111@lid",
        Some(&lid),
        -2,
        "lunch at seven",
    );
    let id = message.id.clone();
    {
        let gone = gone.clone();
        s.fixture
            .store
            .write(move |conn| {
                sessions_repo::upsert(conn, &session(gone.clone()))?;
                switchloft_store::repo::aliases::upsert(
                    conn,
                    &gone,
                    &lid,
                    &contact("15550002222"),
                )?;
                let pk = messages::upsert(conn, &message)?;
                switchloft_store::search::index_body(conn, pk, message.body.as_deref())?;
                sessions_repo::delete(conn, &gone).map(drop)
            })
            .await
            .expect("stores");
    }
    let found = s.from("+1 555 000 2222").await;
    assert!(found.contains(&id), "{found:?}");
    assert!(found.contains(&s.layla), "and the rest of Layla's");
    assert!(s.from("lay").await.contains(&id), "by her name too");
}

/// Review H2 (WAHA pitfall: `@lid` and `@c.us` are one person): a sender id
/// finds the messages stored under either of the person's ids, whichever
/// is typed, in any of its forms.
#[tokio::test]
async fn the_sender_filter_by_id_follows_the_lid_alias() {
    let s = senders().await;
    let both = [s.layla.clone(), s.layla_lid.clone()];
    assert_eq!(s.from("15550002222@c.us").await, both);
    assert_eq!(s.from("15550002222@s.whatsapp.net").await, both);
    assert_eq!(s.from("99887766@lid").await, both);
    assert_eq!(
        s.from("15550003333@c.us").await,
        std::slice::from_ref(&s.omar)
    );
}

/// AC4 (R2) through `App::search`: query text with FTS5's syntax finds
/// what its words find, or nothing, and is never an error.
#[tokio::test]
async fn app_search_never_fails_on_fts5_syntax() {
    let dir = TempDir::new();
    {
        let store = Store::open(&dir.0).await.expect("opens");
        let key = SessionKey {
            server: corpus::server_id(1),
            name: "default".to_owned(),
        };
        let chat = contact("15550001111");
        let bodies = [
            "hello world",
            "meet near the door",
            "a \"quoted\" word",
            "NOT now",
        ];
        store
            .write(move |conn| {
                servers_repo::insert(conn, &server(1))?;
                sessions_repo::upsert(conn, &session(key.clone()))?;
                for (n, body) in bodies.iter().enumerate() {
                    let id = format!("false_15550001111@c.us_M{n}");
                    let ts = i64::try_from(n).expect("fits");
                    let message = text(&key, &chat, &id, Some(&chat), ts, body);
                    let pk = messages::upsert(conn, &message)?;
                    index_message(conn, pk, Some(body), None)?;
                }
                Ok(())
            })
            .await
            .expect("stores");
    }
    let (app, _events) = App::start(&dir.0, Keys::in_memory()).await.expect("starts");
    let cases: &[(&str, usize)] = &[
        ("\"", 0),
        ("*", 0),
        ("-", 0),
        ("(", 0),
        (")", 0),
        ("\"hello", 1),
        ("hello\"", 1),
        ("hel*", 1),
        ("-hello", 1),
        ("(hello", 1),
        ("hello)", 1),
        ("((hello world", 1),
        ("NEAR", 1),
        // "near(hello" is the words "near hello" in a row.
        ("NEAR(hello world", 0),
        ("NEAR(the door", 1),
        ("NEAR(hello world)", 0),
        ("\"quoted\"", 1),
        ("AND", 0),
        ("hello OR door", 0),
        ("NOT", 0),
        ("now NOT", 1),
        ("sender_norm: hello", 0),
        ("^hello", 1),
        ("hello:world", 1),
    ];
    for (text, expected) in cases {
        let page = app
            .search(query(text, 10))
            .await
            .unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(page.items.len(), *expected, "{text}");
        assert_eq!(
            page.total,
            Some(u32::try_from(*expected).expect("fits")),
            "{text}"
        );
    }
}
