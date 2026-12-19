//! Indexes the 10k-message fixture chat through the store's writer, then
//! times 20 searches and a forced index rebuild. The local benchmark from
//! spec M1-11's test plan; CI only compiles it.
//!
//! ```sh
//! just fixtures   # makes tools/fixtures/generated/tenk/messages.jsonl
//! cd core && cargo run --release -p switchloft-store --example search_tenk
//! # or pass another messages.jsonl:
//! cd core && cargo run --release -p switchloft-store --example search_tenk -- path/to/messages.jsonl
//! # or index the fixture 10 times over (100k messages):
//! cd core && cargo run --release -p switchloft-store --example search_tenk -- --repeat 10
//! ```
//!
//! `--repeat N` stores N copies of each fixture message, with their own ids
//! and each copy's timestamps after the previous copy's, so a search finds N
//! times as many messages.
//!
//! The fixture has none of AC3's words, so a few of its messages get one
//! added to their text first (see `PLANTED`): the AC3 searches then show
//! their hit counts and a marked snippet from real fixture text.
//!
//! The store goes in a fresh folder under the system temp folder, which is
//! removed afterwards. The output holds fixture text only: no personal data.

use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use switchloft_store::repo::chats::{self, Chat};
use switchloft_store::repo::messages::{self, Message};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::settings;
use switchloft_store::search::{
    self, NORMALIZE_SETTINGS_KEY, SNIPPET_END, SNIPPET_START, SearchHit, SearchQuery,
};
use switchloft_store::{Store, StoreError};
use tokio::task::JoinSet;
use waha_types::{ChatId, Engine, MessageId, ServerId, SessionKey, SessionStatus, Tier, WaMessage};

/// Words added to fixture messages: (word, every how many messages, from
/// which message).
const PLANTED: &[(&str, usize, usize)] = &[
    ("مُحَمَّد", 3001, 11),
    ("أحمد", 2999, 23),
    ("Café", 4001, 37),
    ("CAFÉ", 4003, 41),
    ("مرحبا", 83, 5),
];

/// The 20 timed searches: AC3's words, common and rare words, prefixes,
/// two-word searches, and a miss.
const QUERIES: &[&str] = &[
    "محمد",
    "احمد",
    "CAFE",
    "مرح",
    "the",
    "t",
    "ال",
    "check",
    "battery",
    "meeting room",
    "وصلت",
    "بخير",
    "شكرا",
    "الطلبية",
    "الاجتماع الساعة",
    "انا",
    "الي",
    "draft review",
    "AND",
    "nothingmatches",
];

/// Messages per write operation.
const ROWS_PER_WRITE: usize = 500;
/// The page size the search UI is expected to ask for.
const PAGE: usize = 50;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tools/fixtures/generated/tenk/messages.jsonl");
    let mut repeat: usize = 1;
    // `args_os`, so a path that isn't valid Unicode is read, not a panic.
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--repeat" {
            repeat = args
                .next()
                .and_then(|count| count.into_string().ok())
                .ok_or("--repeat needs a count")?
                .parse::<usize>()?
                .max(1);
        } else {
            fixture = PathBuf::from(arg);
        }
    }
    let text = std::fs::read_to_string(&fixture).map_err(|error| {
        format!(
            "can't read {}: {error} (run `just fixtures` first)",
            fixture.display()
        )
    })?;
    let wa: Vec<WaMessage> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let chat = match wa.first().map(|m| MessageId::parse(&m.id)) {
        Some(id) => id?.chat().clone(),
        None => return Err("the fixture has no messages".into()),
    };

    let key = SessionKey {
        server: ServerId::new(),
        name: "default".to_owned(),
    };
    let span = match (
        wa.iter().map(|m| m.timestamp).min(),
        wa.iter().map(|m| m.timestamp).max(),
    ) {
        (Some(first), Some(last)) => last - first + 1,
        _ => 1,
    };
    let mut rows = Vec::with_capacity(wa.len() * repeat);
    for copy in 0..repeat {
        let shift = span * i64::try_from(copy)?;
        for m in &wa {
            rows.push(row(&key, &chat, copy_of(m, copy, shift)?)?);
        }
    }
    let mut planted = 0;
    for (word, every, from) in PLANTED {
        for (message, _) in rows.iter_mut().skip(*from).step_by(*every) {
            let body = message.body.take().unwrap_or_default();
            message.body = Some(format!("{body} {word}").trim_start().to_owned());
            planted += 1;
        }
    }
    let count = rows.len();

    let dir = std::env::temp_dir().join(format!("switchloft-search-tenk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).await?;
    store
        .write({
            let key = key.clone();
            let chat = chat.clone();
            move |conn| {
                servers::insert(conn, &server(key.server))?;
                sessions::upsert(conn, &session(key.clone()))?;
                chats::upsert(conn, &new_chat(&key, &chat))?;
                Ok(())
            }
        })
        .await?;

    // Each operation stores and indexes 500 messages; all are queued at
    // once, so the writer fills its batches.
    let started = Instant::now();
    let mut writes = JoinSet::new();
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        let chunk: Vec<(Message, Option<String>)> = rows.by_ref().take(ROWS_PER_WRITE).collect();
        writes.spawn(store.write(move |conn| {
            for (message, sender) in &chunk {
                let pk = messages::upsert(conn, message)?;
                search::index_message(conn, pk, message.body.as_deref(), sender.as_deref())?;
            }
            Ok(())
        }));
    }
    while let Some(done) = writes.join_next().await {
        done??;
    }
    let indexing = started.elapsed();
    println!(
        "indexed {count} messages ({planted} with a planted word) through the writer in {} ({:.0} messages/s)",
        ms(indexing),
        count as f64 / indexing.as_secs_f64()
    );

    // One untimed search first, so every timed one finds the pages cached
    // as a running app would.
    let _ = timed_page(&store, "warm up").await?;
    println!();
    println!("| # | query | first page (≤ {PAGE}) | hits on it | all hits | all pages |");
    println!("|---|---|---|---|---|---|");
    let mut first_pages = Vec::new();
    for (n, text) in QUERIES.iter().enumerate() {
        let (page_time, page_hits) = timed_page(&store, text).await?;
        let (all_time, all_hits) = timed_walk(&store, text).await?;
        first_pages.push(page_time);
        println!(
            "| {} | `{text}` | {} | {} | {} | {} |",
            n + 1,
            ms(page_time),
            page_hits.len(),
            all_hits.len(),
            ms(all_time)
        );
    }
    first_pages.sort();
    println!();
    println!(
        "first page: median {}, slowest {}",
        ms(first_pages[first_pages.len() / 2]),
        ms(first_pages[first_pages.len() - 1])
    );

    println!();
    println!("AC3 on the fixture ([ ] are the snippet markers U+0002 and U+0003):");
    for text in ["محمد", "مُحَمَّد", "احمد", "أحمد", "CAFE", "café", "مرح"]
    {
        let (_, hits) = timed_walk(&store, text).await?;
        let ordered = hits
            .windows(2)
            .all(|pair| (pair[0].ts, pair[0].pk) > (pair[1].ts, pair[1].pk));
        let snippet = hits.first().map(|hit| visible(&hit.snippet));
        println!(
            "  {text}: {} hits, newest first: {ordered}, first snippet: {}",
            hits.len(),
            snippet.as_deref().unwrap_or("-")
        );
    }

    // Force a rebuild: store a marker from an older normalization, then
    // reopen. Opening rebuilds the index before it returns.
    store
        .write(|conn| {
            settings::set(
                conn,
                NORMALIZE_SETTINGS_KEY,
                &serde_json::json!({ "version": 0 }),
            )
        })
        .await?;
    drop(store);
    let started = Instant::now();
    let store = Store::open(&dir).await?;
    let rebuild = started.elapsed();
    let (_, after) = timed_walk(&store, "مرح").await?;
    drop(store);
    let started = Instant::now();
    let store = Store::open(&dir).await?;
    let plain_open = started.elapsed();
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
    println!();
    println!(
        "open with a forced rebuild of {count} messages: {}; `مرح` then finds {} hits",
        ms(rebuild),
        after.len()
    );
    println!("open without a rebuild: {}", ms(plain_open));
    Ok(())
}

fn ms(duration: Duration) -> String {
    format!("{:.2} ms", duration.as_secs_f64() * 1000.0)
}

/// The snippet with its markers shown as brackets.
fn visible(snippet: &str) -> String {
    snippet
        .replace(SNIPPET_START, "[")
        .replace(SNIPPET_END, "]")
}

/// The first page for `text`, and how long it took.
async fn timed_page(store: &Store, text: &str) -> Result<(Duration, Vec<SearchHit>), StoreError> {
    let query = SearchQuery::new(text, PAGE);
    let started = Instant::now();
    let page = store.read(move |conn| search::search(conn, &query)).await?;
    Ok((started.elapsed(), page.items))
}

/// Every hit for `text`, 500 per page, and how long it took.
async fn timed_walk(store: &Store, text: &str) -> Result<(Duration, Vec<SearchHit>), StoreError> {
    let mut query = SearchQuery::new(text, switchloft_store::repo::MAX_PAGE_LIMIT);
    let started = Instant::now();
    let hits = store
        .read(move |conn| {
            let mut hits = Vec::new();
            loop {
                let page = search::search(conn, &query)?;
                hits.extend(page.items);
                match page.next {
                    Some(next) => query.cursor = Some(next),
                    None => return Ok(hits),
                }
            }
        })
        .await?;
    Ok((started.elapsed(), hits))
}

fn server(id: ServerId) -> Server {
    Server {
        id,
        name: "Benchmark".to_owned(),
        base_url: "http://localhost:3000".to_owned(),
        engine: Engine::Gows,
        version: None,
        tier: Tier::Core,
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
        status: SessionStatus::Working,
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

fn new_chat(key: &SessionKey, chat: &ChatId) -> Chat {
    Chat {
        session: key.clone(),
        chat_id: chat.clone(),
        name: None,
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

/// Copy number `copy` of a fixture message: copy 0 is the message itself;
/// later copies get their own id and are `shift` seconds later.
fn copy_of(wa: &WaMessage, copy: usize, shift: i64) -> Result<WaMessage, Box<dyn Error>> {
    if copy == 0 {
        return Ok(wa.clone());
    }
    let id = MessageId::parse(&wa.id)?;
    let participant = id
        .participant()
        .map(|participant| format!("_{participant}"))
        .unwrap_or_default();
    Ok(WaMessage {
        id: format!(
            "{}_{}_{}C{copy}{participant}",
            id.from_me(),
            id.chat(),
            id.bare()
        ),
        timestamp: wa.timestamp + shift,
        ..wa.clone()
    })
}

/// A store row for a fixture message, roughly as ingest (M3-04) will build
/// it, and the sender name to index: the fixture has no contact names, so
/// the sender's number stands in.
fn row(
    key: &SessionKey,
    chat: &ChatId,
    wa: WaMessage,
) -> Result<(Message, Option<String>), Box<dyn Error>> {
    let id = MessageId::parse(&wa.id)?;
    let sender = wa
        .participant
        .as_deref()
        .or(wa.from.as_deref())
        .and_then(|sender| ChatId::parse(sender).ok());
    let sender_name = sender.as_ref().map(|sender| {
        sender
            .to_string()
            .split('@')
            .next()
            .unwrap_or_default()
            .to_owned()
    });
    let raw_json = serde_json::to_string(&wa)?;
    let message = Message {
        session: key.clone(),
        chat_id: chat.clone(),
        id,
        temp_id: None,
        sender_id: sender,
        ts: wa.timestamp,
        kind: if wa.has_media { "media" } else { "text" }.to_owned(),
        body: wa.body,
        has_media: wa.has_media,
        media_hash: None,
        quoted_msg_id: wa.reply_to.as_ref().and_then(|reply| reply.id.clone()),
        quoted_body: wa.reply_to.and_then(|reply| reply.body),
        ack: wa.ack,
        edited_at: None,
        revoked: false,
        source: wa.source,
        extra_json: None,
        raw_json: Some(raw_json),
    };
    Ok((message, sender_name))
}
