//! Times 100 searches through `App::search` on the store's fixed-seed 10k
//! corpus (spec M3-21, AC6, R8): each normalizes the query, searches and
//! counts in the store on the read pool, reads the hits' names and builds
//! their snippets and highlights. It prints p50, p95 and the slowest.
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
use switchloft_store::search::corpus;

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

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("switchloft-search-perf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let started = Instant::now();
    let built = {
        let store = Store::open(&dir).await?;
        corpus::build(&store).await?
    };
    println!(
        "corpus: {} filler + {} planted messages, built in {:.1?}",
        corpus::FILLER,
        built.planted.len(),
        started.elapsed()
    );
    let (app, _events) = App::start(&dir, Keys::in_memory()).await?;
    let group = ChatRef {
        session: built.main.clone(),
        chat_id: corpus::group(),
    };
    let query = |text: &str, in_chat: bool| SearchQuery {
        text: text.to_owned(),
        chat: in_chat.then(|| group.clone()),
        limit: PAGE,
        ..SearchQuery::default()
    };

    // One pass to warm the caches, untimed.
    for (text, in_chat) in QUERIES {
        app.search(query(text, *in_chat)).await?;
    }
    let mut times = Vec::new();
    let mut rows = Vec::new();
    for round in 0..5 {
        for (text, in_chat) in QUERIES {
            let started = Instant::now();
            let page = app.search(query(text, *in_chat)).await?;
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
    println!("first round:");
    for row in rows {
        println!("{row}");
    }
    let mut sorted = times.clone();
    sorted.sort();
    println!(
        "{} searches of {PAGE} hits: p50 {:.2?}, p95 {:.2?}, max {:.2?}",
        times.len(),
        percentile(&sorted, 0.50),
        percentile(&sorted, 0.95),
        sorted.last().copied().unwrap_or_default()
    );
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
