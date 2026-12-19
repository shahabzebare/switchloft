//! Writes the 10k-message fixture chat through the store's writer and prints
//! how long it took. The local benchmark from spec M1-10's test plan; CI only
//! compiles it.
//!
//! ```sh
//! just fixtures   # makes tools/fixtures/generated/tenk/messages.jsonl
//! cd core && cargo run --release -p switchloft-store --example write_tenk
//! # or pass another messages.jsonl:
//! cd core && cargo run --release -p switchloft-store --example write_tenk -- path/to/messages.jsonl
//! ```
//!
//! The store goes in a fresh folder under the system temp folder, which is
//! removed afterwards.

use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use switchloft_store::Store;
use switchloft_store::repo::chats::{self, Chat};
use switchloft_store::repo::messages::{self, Message};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::{Direction, MAX_PAGE_LIMIT};
use tokio::task::JoinSet;
use waha_types::{ChatId, Engine, MessageId, ServerId, SessionKey, SessionStatus, Tier, WaMessage};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let fixture = std::env::args_os().nth(1).map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../tools/fixtures/generated/tenk/messages.jsonl")
        },
        PathBuf::from,
    );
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
    let rows = wa
        .into_iter()
        .map(|m| message(&key, &chat, m))
        .collect::<Result<Vec<_>, _>>()?;
    let count = rows.len();

    let dir = std::env::temp_dir().join(format!("switchloft-write-tenk-{}", std::process::id()));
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

    // Every upsert is queued at once (the queue holds 1 024; the rest wait
    // for room), so the writer fills its batches.
    let started = Instant::now();
    let mut writes = JoinSet::new();
    for row in rows {
        writes.spawn(store.write(move |conn| messages::upsert(conn, &row)));
    }
    while let Some(done) = writes.join_next().await {
        done??;
    }
    let elapsed = started.elapsed();

    // Read the chat back, page by page, to check every message landed.
    let stored = store
        .read(move |conn| {
            let mut stored = 0;
            let mut cursor = None;
            loop {
                let page =
                    messages::page(conn, &key, &chat, cursor, Direction::Older, MAX_PAGE_LIMIT)?;
                stored += page.items.len();
                match page.next {
                    Some(next) => cursor = Some(next),
                    None => return Ok(stored),
                }
            }
        })
        .await?;
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);

    println!(
        "wrote {count} messages through the writer in {:.1} ms ({:.0} messages/s); read back {stored}",
        elapsed.as_secs_f64() * 1000.0,
        count as f64 / elapsed.as_secs_f64()
    );
    Ok(())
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

/// A store row for a fixture message, roughly as ingest (M3-04) will build it.
fn message(key: &SessionKey, chat: &ChatId, wa: WaMessage) -> Result<Message, Box<dyn Error>> {
    let id = MessageId::parse(&wa.id)?;
    let sender = wa
        .participant
        .as_deref()
        .or(wa.from.as_deref())
        .and_then(|sender| ChatId::parse(sender).ok());
    let raw_json = serde_json::to_string(&wa)?;
    Ok(Message {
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
    })
}
