//! AC3 (spec M1-11): search over a 10k-message corpus shaped like P0-08's
//! fixture chat: one group of 10 000 mixed Arabic and English messages from
//! seven senders, written through the store's writer.
//!
//! The corpus is built here, from a fixed seed, rather than read from
//! `tools/fixtures/generated/tenk`: that file is git-ignored, CI doesn't
//! generate it, and it has none of AC3's words. The words are planted into
//! the corpus instead, next to near misses, and none of the filler starts
//! with what the tests search for. `examples/search_tenk.rs` runs the same
//! searches over the real fixture, locally.

use std::collections::{BTreeSet, HashSet};

use tokio::task::JoinSet;
use waha_types::{ChatId, SessionKey};

use crate::repo::messages::{Message, MessageCursor, MessagePk};
use crate::repo::{servers, sessions};
use crate::search::{SNIPPET_END, SNIPPET_START, SearchHit, SearchQuery, search};
use crate::test_support::{self as support, TempDir};
use crate::{Store, StoreError};

/// The filler messages in the main chat.
const FILLER: usize = 10_000;
/// Messages per write operation.
const ROWS_PER_WRITE: usize = 500;
/// The corpus's first timestamp: 2025-01-01, as in P0-08.
const BASE_TS: i64 = 1_735_689_600;

/// Filler words. None starts with محمد, احمد, cafe, مرح or and, in any
/// letter form.
const WORDS: &[&str] = &[
    "see",
    "you",
    "at",
    "ten",
    "the",
    "meeting",
    "is",
    "moved",
    "please",
    "check",
    "second",
    "page",
    "thanks",
    "for",
    "photos",
    "lunch",
    "tomorrow",
    "call",
    "me",
    "when",
    "free",
    "notes",
    "are",
    "in",
    "document",
    "good",
    "morning",
    "night",
    "weekend",
    "plan",
    "ready",
    "send",
    "file",
    "later",
    "today",
    "office",
    "train",
    "late",
    "coffee",
    "كل",
    "عام",
    "وأنتم",
    "بخير",
    "أرسلت",
    "لك",
    "الصور",
    "الملاحظات",
    "في",
    "المستند",
    "صباح",
    "الخير",
    "مساء",
    "شكراً",
    "جزيلاً",
    "الاجتماع",
    "غداً",
    "الساعة",
    "العاشرة",
    "نراكم",
    "قريباً",
    "تم",
    "التأجيل",
    "الملف",
    "جاهز",
    "اتصل",
    "بي",
    "عندما",
    "تكون",
    "متفرغاً",
    "السلام",
    "عليكم",
    "كيف",
    "الحال",
    "الحمد",
    "لله",
    "إن",
    "شاء",
    "الله",
    "مـمـتاز",
    "یک",
    "کتاب",
];

/// The group's senders, by display name.
const SENDERS: &[&str] = &[
    "Sara Ali",
    "Omar Khan",
    "ليلى حسن",
    "يوسف كريم",
    "Noor Salem",
    "خالد يوسف",
    "Dana Rami",
];

/// SplitMix64: a small deterministic generator, so the corpus is the same
/// on every run and every OS.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n).expect("fits");
        usize::try_from(self.next() % n).expect("fits")
    }
}

/// What a corpus row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Tag {
    Filler,
    /// مُحَمَّد, with harakat.
    Muhammad,
    /// أحمد, with hamza.
    Ahmad,
    /// café or CAFÉ.
    Cafe,
    /// مرحبا in the main session.
    Marhaba,
    /// مرحبا in the second session on server 1.
    MarhabaWork,
    /// مرحبا on server 2.
    MarhabaSecond,
    /// Near misses: محمود, caffeine, band, مرجان.
    NearMiss,
}

struct Row {
    tag: Tag,
    message: Message,
    sender: Option<&'static str>,
}

/// The built corpus, and the row ids of each kind of planted row.
struct Corpus {
    _dir: TempDir,
    store: Store,
    main: SessionKey,
    work: SessionKey,
    second: SessionKey,
    planted: Vec<(Tag, MessagePk)>,
}

impl Corpus {
    fn pks(&self, tags: &[Tag]) -> BTreeSet<MessagePk> {
        self.planted
            .iter()
            .filter(|(tag, _)| tags.contains(tag))
            .map(|(_, pk)| *pk)
            .collect()
    }

    /// Every hit for `query`, page after page.
    async fn walk(&self, query: SearchQuery) -> Vec<SearchHit> {
        self.store
            .read(move |conn| {
                let mut query = query;
                let mut hits = Vec::new();
                loop {
                    let page = search(conn, &query)?;
                    assert!(page.items.len() <= query.limit);
                    hits.extend(page.items);
                    match page.next {
                        Some(next) => query.cursor = Some(next),
                        None => return Ok(hits),
                    }
                }
            })
            .await
            .expect("searches")
    }

    async fn find(&self, text: &str) -> Vec<SearchHit> {
        self.walk(SearchQuery::new(text, 500)).await
    }
}

/// Adds a text message from the next sender in turn.
fn push(rows: &mut Vec<Row>, tag: Tag, session: &SessionKey, chat: &ChatId, ts: i64, body: String) {
    let n = rows.len();
    rows.push(Row {
        tag,
        message: text_message(session, chat, n, ts, body),
        sender: Some(SENDERS[n % SENDERS.len()]),
    });
}

fn group() -> ChatId {
    ChatId::parse("120363000000000002@g.us").expect("valid")
}

fn text_message(session: &SessionKey, chat: &ChatId, n: usize, ts: i64, body: String) -> Message {
    Message {
        sender_id: Some(support::chat_id(&format!("1555000{:04}", n % 7))),
        ..support::message_with_body(session, chat, &format!("C{n:06}"), ts, &body)
    }
}

/// Builds the corpus: 10 000 filler messages and the planted rows, shuffled
/// so row ids don't follow timestamps, written 500 per write operation
/// (each message stored and indexed in the same operation).
async fn corpus() -> Corpus {
    let dir = TempDir::new("search-corpus");
    let store = Store::open(dir.path()).await.expect("opens");
    let main = support::session_key(support::server_id(1), "default");
    let work = support::session_key(support::server_id(1), "work");
    let second = support::session_key(support::server_id(2), "default");
    {
        let (work, second) = (work.clone(), second.clone());
        store
            .write(move |conn| {
                support::seed_session_in(conn)?;
                servers::insert(conn, &support::server(2))?;
                sessions::upsert(conn, &support::session(work))?;
                sessions::upsert(conn, &support::session(second))?;
                Ok(())
            })
            .await
            .expect("seeds");
    }

    let mut rng = Rng(0x5EED_0011_2026_0031);
    let mut rows = Vec::new();
    for n in 0..FILLER {
        let length = 3 + rng.below(6);
        let body: Vec<&str> = (0..length).map(|_| WORDS[rng.below(WORDS.len())]).collect();
        // About two messages per timestamp, out of order.
        let ts = BASE_TS + i64::try_from((n * 7919) % FILLER / 2).expect("fits") * 60;
        push(&mut rows, Tag::Filler, &main, &group(), ts, body.join(" "));
    }
    let planted: &[(Tag, &[&str])] = &[
        (
            Tag::Muhammad,
            &["رأيت مُحَمَّد اليوم", "مُحَمَّدٌ في المكتب", "سلام يا مُحَمَّد"],
        ),
        (
            Tag::Ahmad,
            &["أحمد سيتأخر", "اتصل أحمد مساءً", "مع أحمد غداً"],
        ),
        (Tag::Cafe, &["Meet me at the Café", "CAFÉ closed today"]),
        (
            Tag::NearMiss,
            &[
                "محمود هنا",
                "مع محمود",
                "caffeine again",
                "band practice",
                "مرجان",
            ],
        ),
    ];
    for (tag, bodies) in planted {
        for body in *bodies {
            let ts = BASE_TS + i64::try_from(rng.below(FILLER / 2)).expect("fits") * 60;
            push(&mut rows, *tag, &main, &group(), ts, (*body).to_owned());
        }
    }
    let greetings = ["مرحبا بالجميع", "مـرحبا يا شباب", "مرحباً", "أهلاً و مرحبا"];
    for n in 0..120_usize {
        // 30 timestamps, four messages each: a page of 25 ends inside a
        // run of equal timestamps.
        let ts = BASE_TS + i64::try_from((n * 53) % 120 / 4).expect("fits") * 6000 + 30;
        push(
            &mut rows,
            Tag::Marhaba,
            &main,
            &group(),
            ts,
            greetings[n % greetings.len()].to_owned(),
        );
    }
    for n in 0..5_i64 {
        push(
            &mut rows,
            Tag::MarhabaWork,
            &work,
            &group(),
            BASE_TS + n * 7000,
            "مرحبا من العمل".to_owned(),
        );
    }
    let elsewhere = support::chat_id("15550003333");
    for n in 0..4_i64 {
        push(
            &mut rows,
            Tag::MarhabaSecond,
            &second,
            &elsewhere,
            BASE_TS + n * 9000,
            "مرحبا من هناك".to_owned(),
        );
    }

    // Fisher-Yates, so row ids follow neither timestamps nor kinds.
    for i in (1..rows.len()).rev() {
        rows.swap(i, rng.below(i + 1));
    }
    let mut writes = JoinSet::new();
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        let chunk: Vec<Row> = rows.by_ref().take(ROWS_PER_WRITE).collect();
        writes.spawn(store.write(move |conn| {
            chunk
                .iter()
                .map(|row| {
                    let pk = support::store_and_index(conn, &row.message, row.sender)?;
                    Ok((row.tag, pk))
                })
                .collect::<Result<Vec<_>, StoreError>>()
        }));
    }
    let mut planted = Vec::new();
    while let Some(done) = writes.join_next().await {
        let tagged = done.expect("the task finishes").expect("writes");
        planted.extend(tagged.into_iter().filter(|(tag, _)| *tag != Tag::Filler));
    }
    Corpus {
        _dir: dir,
        store,
        main,
        work,
        second,
        planted,
    }
}

fn pk_set(hits: &[SearchHit]) -> BTreeSet<MessagePk> {
    hits.iter().map(|hit| hit.pk).collect()
}

/// Every hit's snippet marks `word` as a match.
fn assert_marked(hits: &[SearchHit], word: &str) {
    let marked = format!("{SNIPPET_START}{word}{SNIPPET_END}");
    for hit in hits {
        assert!(hit.snippet.contains(&marked), "{:?}", hit.snippet);
    }
}

/// AC3: `محمد` finds `مُحَمَّد` and `احمد` finds `أحمد`, in any written
/// form, and never the near miss `محمود`.
#[tokio::test]
async fn corpus_finds_arabic_words_across_harakat_and_alef_forms() {
    let corpus = corpus().await;
    let muhammad = corpus.pks(&[Tag::Muhammad]);
    let ahmad = corpus.pks(&[Tag::Ahmad]);
    assert_eq!((muhammad.len(), ahmad.len()), (3, 3));
    for text in ["محمد", "مُحَمَّد", "مـحـمـد"] {
        let hits = corpus.find(text).await;
        assert_eq!(pk_set(&hits), muhammad, "{text}");
        assert_marked(&hits, "محمد");
    }
    for text in ["احمد", "أحمد", "إحمد", "آحمد"] {
        let hits = corpus.find(text).await;
        assert_eq!(pk_set(&hits), ahmad, "{text}");
        assert_marked(&hits, "احمد");
    }
    let near = corpus.find("محمو").await;
    assert_eq!(near.len(), 2, "only محمود");
    assert!(pk_set(&near).is_disjoint(&muhammad));
}

/// AC3: `CAFE` finds `café` and `CAFÉ`, and `مرح` finds every `مرحبا`;
/// the near misses `caffeine` and `مرجان` stay out.
#[tokio::test]
async fn corpus_finds_latin_words_across_case_and_accents_and_arabic_prefixes() {
    let corpus = corpus().await;
    let cafe = corpus.pks(&[Tag::Cafe]);
    assert_eq!(cafe.len(), 2);
    for text in ["CAFE", "cafe", "Café", "CAFÉ", "caf"] {
        let hits = corpus.find(text).await;
        let expected: BTreeSet<MessagePk> = if text == "caf" {
            let mut with_near_miss = cafe.clone();
            with_near_miss.extend(corpus.find("caffeine").await.iter().map(|hit| hit.pk));
            with_near_miss
        } else {
            cafe.clone()
        };
        assert_eq!(pk_set(&hits), expected, "{text}");
        if text != "caf" {
            assert_marked(&hits, "café");
        }
    }
    let marhaba = corpus.pks(&[Tag::Marhaba, Tag::MarhabaWork, Tag::MarhabaSecond]);
    assert_eq!(marhaba.len(), 129);
    for text in ["مرح", "مرحبا", "مـرحـبـا", "مَرْحَبًا"] {
        let hits = corpus.find(text).await;
        assert_eq!(pk_set(&hits), marhaba, "{text}");
        assert_marked(&hits, "مرحبا");
    }
}

/// AC3, R5: results come newest first, and paging through them 25 at a
/// time visits each match once, across runs of equal timestamps. The
/// filters give their subsets.
#[tokio::test]
async fn corpus_results_are_newest_first_and_paging_repeats_nothing() {
    let corpus = corpus().await;
    let check = |hits: &[SearchHit], expected: &BTreeSet<MessagePk>, what: &str| {
        let cursors: Vec<MessageCursor> = hits.iter().map(SearchHit::cursor).collect();
        assert!(
            cursors.windows(2).all(|pair| pair[0] > pair[1]),
            "{what}: strictly newest first by (ts, ord, pk)"
        );
        let unique: HashSet<MessagePk> = hits.iter().map(|hit| hit.pk).collect();
        assert_eq!(unique.len(), hits.len(), "{what}: nothing repeated");
        assert_eq!(&pk_set(hits), expected, "{what}: nothing skipped");
    };
    let everywhere = corpus.pks(&[Tag::Marhaba, Tag::MarhabaWork, Tag::MarhabaSecond]);
    let hits = corpus.walk(SearchQuery::new("مرح", 25)).await;
    check(&hits, &everywhere, "everywhere");
    let tied = hits.windows(2).any(|pair| pair[0].ts == pair[1].ts);
    assert!(tied, "the corpus has equal timestamps among the hits");

    let cases = [
        (
            "server 1",
            SearchQuery {
                server: Some(support::server_id(1)),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::Marhaba, Tag::MarhabaWork]),
        ),
        (
            "server 2",
            SearchQuery {
                server: Some(support::server_id(2)),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::MarhabaSecond]),
        ),
        (
            "main session",
            SearchQuery {
                session: Some(corpus.main.clone()),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::Marhaba]),
        ),
        (
            "work session",
            SearchQuery {
                session: Some(corpus.work.clone()),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::MarhabaWork]),
        ),
        (
            "second server's session",
            SearchQuery {
                session: Some(corpus.second.clone()),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::MarhabaSecond]),
        ),
        (
            "group chat",
            SearchQuery {
                chat: Some(group()),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::Marhaba, Tag::MarhabaWork]),
        ),
        (
            "group chat in the main session",
            SearchQuery {
                session: Some(corpus.main.clone()),
                chat: Some(group()),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::Marhaba]),
        ),
    ];
    for (what, query, expected) in cases {
        let hits = corpus.walk(query).await;
        check(&hits, &expected, what);
    }
}
