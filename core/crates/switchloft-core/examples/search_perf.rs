//! Times searches through `App::search` on the store's fixed-seed 10k
//! corpus (spec M3-21, AC6, R8): each normalizes the query, searches and
//! counts in the store on the read pool, reads the hits' names and builds
//! their snippets and highlights. It prints p50, p95 and the slowest of 100
//! searches without a sender, and of 100 with one (review 2, M3).
//!
//! For the sender filter, the corpus gets 2,007 named direct chats in its
//! main session, each with an `@lid` alias: the seven senders by their
//! names, and 2,000 more, 700 of them named "Sara …", so `sara` finds 701
//! people and 1,402 ids.
//!
//! ```sh
//! cd core && cargo run --release -p switchloft-core --features test-util --example search_perf
//! ```
//!
//! The store goes in a fresh folder under the system temp folder, which is
//! removed afterwards. Keys are in memory; nothing goes over the network.
//! The output holds corpus words only: no personal data.

use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use switchloft_core::app::{App, Keys};
use switchloft_core::events::ChatRef;
use switchloft_core::search::SearchQuery;
use switchloft_store::Store;
use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::{self, Chat};
use switchloft_store::search::corpus;
use waha_types::{ChatId, SessionKey};

/// The searches: the spec's Arabic folds, English, prefixes, common and
/// rare words, two words, misses and FTS5 syntax, everywhere and in one
/// chat. 20 of them, five times over.
const QUERIES: &[(&str, bool)] = &[
    ("علي", false),
    ("احمد", false),
    ("كتاب", false),
    ("مرحبا", false),
    ("مرح", true),
    ("invoice", false),
    ("invo", false),
    ("cafe", false),
    ("t", false),
    ("the", true),
    ("ال", false),
    ("meeting", false),
    ("الاجتماع الساعة", false),
    ("see you", true),
    ("محمد", false),
    ("coffee late", false),
    ("nothingmatches", false),
    ("\"(NEAR", false),
    ("صباح الخير", true),
    ("t h", false),
];

/// The searches with a sender: by a name that 701 people have, by a name
/// one person has, in Arabic, by a phone number and by an `@lid` id,
/// everywhere and in one chat. Five of them, 20 times over.
const SENDER_QUERIES: &[(&str, &str, bool)] = &[
    ("t", "sara", false),
    ("مرح", "ليلى", false),
    ("the", "omar khan", true),
    ("see", "+1 555 000 0004", false),
    ("ال", "900000005@lid", false),
];

/// The page size the search UI asks for.
const PAGE: u32 = 50;

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    // Nearest rank: the smallest value with at least p of them at or below.
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn summary(what: &str, times: &[Duration]) -> String {
    let mut sorted = times.to_vec();
    sorted.sort();
    format!(
        "{} {what} of {PAGE} hits: p50 {:.2?}, p95 {:.2?}, max {:.2?}",
        times.len(),
        percentile(&sorted, 0.50),
        percentile(&sorted, 0.95),
        sorted.last().copied().unwrap_or_default()
    )
}

fn named(main: &SessionKey, id: &ChatId, name: &str) -> Chat {
    Chat {
        session: main.clone(),
        chat_id: id.clone(),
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

/// The named chats and aliases of the module docs.
async fn name_people(store: &Store, main: SessionKey) -> Result<(), Box<dyn Error>> {
    store
        .write(move |conn| {
            let mut people: Vec<(ChatId, String)> = corpus::SENDERS
                .iter()
                .enumerate()
                .map(|(n, name)| (corpus::sender_id(n), (*name).to_owned()))
                .collect();
            for n in 0..2_000_u32 {
                let name = if n < 700 {
                    format!("Sara {n}")
                } else {
                    format!("Person {n}")
                };
                people.push((
                    ChatId::parse(&format!("1666{n:07}@c.us")).expect("valid"),
                    name,
                ));
            }
            for (n, (id, name)) in people.iter().enumerate() {
                chats::upsert(conn, &named(&main, id, name))?;
                let lid = ChatId::parse(&format!("9{n:08}@lid")).expect("valid");
                aliases::upsert(conn, &main, &lid, id)?;
            }
            Ok(())
        })
        .await?;
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("switchloft-search-perf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let started = Instant::now();
    let built = {
        let store = Store::open(&dir).await?;
        let built = corpus::build(&store).await?;
        name_people(&store, built.main.clone()).await?;
        built
    };
    println!(
        "corpus: {} filler + {} planted messages, 2007 named chats with aliases, built in {:.1?}",
        corpus::FILLER,
        built.planted.len(),
        started.elapsed()
    );
    let (app, _events) = App::start(&dir, Keys::in_memory()).await?;
    let group = ChatRef {
        session: built.main.clone(),
        chat_id: corpus::group(),
    };
    let query = |text: &str, sender: Option<&str>, in_chat: bool| SearchQuery {
        text: text.to_owned(),
        chat: in_chat.then(|| group.clone()),
        sender: sender.map(str::to_owned),
        limit: PAGE,
        ..SearchQuery::default()
    };

    // One pass to warm the caches, untimed.
    for (text, in_chat) in QUERIES {
        app.search(query(text, None, *in_chat)).await?;
    }
    for (text, sender, in_chat) in SENDER_QUERIES {
        app.search(query(text, Some(sender), *in_chat)).await?;
    }
    let mut rows = Vec::new();
    let mut times = Vec::new();
    for round in 0..5 {
        for (text, in_chat) in QUERIES {
            let started = Instant::now();
            let page = app.search(query(text, None, *in_chat)).await?;
            let took = started.elapsed();
            times.push(took);
            if round == 0 {
                let total = page.total.map_or("-".to_owned(), |t| t.to_string());
                let scope = if *in_chat { "chat" } else { "all" };
                rows.push(format!(
                    "  {text:<18} {scope:<4} {:>3} hits, total {total:>5}, {took:>9.2?}",
                    page.items.len()
                ));
            }
        }
    }
    let mut sender_times = Vec::new();
    for round in 0..20 {
        for (text, sender, in_chat) in SENDER_QUERIES {
            let started = Instant::now();
            let page = app.search(query(text, Some(sender), *in_chat)).await?;
            let took = started.elapsed();
            sender_times.push(took);
            if round == 0 {
                let total = page.total.map_or("-".to_owned(), |t| t.to_string());
                let scope = if *in_chat { "chat" } else { "all" };
                rows.push(format!(
                    "  {text:<6} from {sender:<16} {scope:<4} {:>3} hits, total {total:>5}, {took:>9.2?}",
                    page.items.len()
                ));
            }
        }
    }
    println!("first round:");
    for row in rows {
        println!("{row}");
    }
    println!("{}", summary("searches", &times));
    println!("{}", summary("searches with a sender", &sender_times));
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
