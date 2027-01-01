//! AC3 (spec M1-11): search over a 10k-message corpus shaped like P0-08's
//! fixture chat: one group of 10 000 mixed Arabic and English messages from
//! seven senders, written through the store's writer.
//!
//! The corpus is [`corpus::build`]'s, from a fixed seed, rather than read
//! from `tools/fixtures/generated/tenk`: that file is git-ignored, CI
//! doesn't generate it, and it has none of AC3's words. The words are
//! planted into the corpus instead, next to near misses.
//! `examples/search_tenk.rs` runs the same searches over the real fixture,
//! locally. Spec M3-21 planted more rows, among them two `مرحبا` with a
//! ZWNJ inside ([`Tag::MarhabaZwnj`]), in the main session's group: they
//! are in the results for `مرح` below.

use std::collections::{BTreeSet, HashSet};

use crate::Store;
use crate::repo::messages::{MessageCursor, MessagePk};
use crate::search::corpus::{self, Corpus, Tag, group};
use crate::search::{SNIPPET_END, SNIPPET_START, SearchHit, SearchQuery, search};
use crate::test_support::{self as support, TempDir};

/// The built corpus, in a store of its own.
struct Built {
    _dir: TempDir,
    store: Store,
    corpus: Corpus,
}

impl Built {
    fn pks(&self, tags: &[Tag]) -> BTreeSet<MessagePk> {
        self.corpus.pks(tags)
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

/// Builds the corpus (see [`corpus::build`]) in a new store.
async fn corpus() -> Built {
    let dir = TempDir::new("search-corpus");
    let store = Store::open(dir.path()).await.expect("opens");
    let corpus = corpus::build(&store).await.expect("builds");
    Built {
        _dir: dir,
        store,
        corpus,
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
    let marhaba = corpus.pks(&[
        Tag::Marhaba,
        Tag::MarhabaZwnj,
        Tag::MarhabaWork,
        Tag::MarhabaSecond,
    ]);
    assert_eq!(marhaba.len(), 131);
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
    let everywhere = corpus.pks(&[
        Tag::Marhaba,
        Tag::MarhabaZwnj,
        Tag::MarhabaWork,
        Tag::MarhabaSecond,
    ]);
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
            corpus.pks(&[Tag::Marhaba, Tag::MarhabaZwnj, Tag::MarhabaWork]),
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
                sessions: vec![corpus.corpus.main.clone()],
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::Marhaba, Tag::MarhabaZwnj]),
        ),
        (
            "work session",
            SearchQuery {
                sessions: vec![corpus.corpus.work.clone()],
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::MarhabaWork]),
        ),
        (
            "second server's session",
            SearchQuery {
                sessions: vec![corpus.corpus.second.clone()],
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
            corpus.pks(&[Tag::Marhaba, Tag::MarhabaZwnj, Tag::MarhabaWork]),
        ),
        (
            "group chat in the main session",
            SearchQuery {
                sessions: vec![corpus.corpus.main.clone()],
                chat: Some(group()),
                ..SearchQuery::new("مرح", 25)
            },
            corpus.pks(&[Tag::Marhaba, Tag::MarhabaZwnj]),
        ),
    ];
    for (what, query, expected) in cases {
        let hits = corpus.walk(query).await;
        check(&hits, &expected, what);
    }
}
