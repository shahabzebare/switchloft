//! A 10k-message search corpus from a fixed seed (spec M1-11, AC3; spec
//! M3-21, AC1 and AC6): one group of 10 000 mixed Arabic and English
//! messages from seven senders, shaped like P0-08's fixture chat, with the
//! words the search tests look for planted next to near misses. It is
//! written through the store's writer, each message stored and indexed in
//! the same write operation, as ingest does.
//!
//! The corpus is built from a seed rather than read from
//! `tools/fixtures/generated/tenk`: that file is git-ignored, CI doesn't
//! generate it, and it has none of the tested words. None of the filler
//! starts with a planted word, except where a test says so (`علي` is the
//! start of the filler word `عليكم`, and the filler has `کتاب`).
//!
//! For tests and benchmarks only: the `test-util` feature, which only
//! [dev-dependencies] turn on.

use tokio::task::JoinSet;
use waha_types::{ChatId, Engine, MessageId, ServerId, SessionKey, SessionStatus, Tier};

use crate::repo::messages::{self, Message, MessagePk};
use crate::repo::servers::{self, Server};
use crate::repo::sessions::{self, Session};
use crate::search::index_message;
use crate::{Store, StoreError};

/// The filler messages in the main chat.
pub const FILLER: usize = 10_000;
/// Messages per write operation.
const ROWS_PER_WRITE: usize = 500;
/// The corpus's first timestamp: 2025-01-01, as in P0-08.
pub const BASE_TS: i64 = 1_735_689_600;

/// Filler words. None starts with محمد, احمد, cafe, مرح, invo, كتب or and,
/// in any letter form. `عليكم` starts with `علي`, and `کتاب` is `كتاب`
/// folded: the tests of those words count the filler in.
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
pub const SENDERS: &[&str] = &[
    "Sara Ali",
    "Omar Khan",
    "ليلى حسن",
    "يوسف كريم",
    "Noor Salem",
    "خالد يوسف",
    "Dana Rami",
];

/// What a corpus row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    /// Filler.
    Filler,
    /// مُحَمَّد, with harakat.
    Muhammad,
    /// أحمد, with hamza.
    Ahmad,
    /// café or CAFÉ.
    Cafe,
    /// مرحبا in the main session, one in four with tatweel (مـرحبا).
    Marhaba,
    /// مرحبا in the second session on server 1.
    MarhabaWork,
    /// مرحبا on server 2.
    MarhabaSecond,
    /// مرحبا with a ZWNJ inside (مر‌حبا), in the main session.
    MarhabaZwnj,
    /// على (with alef maqsura) and عليّ (with shadda) (spec M3-21, AC1).
    Ali,
    /// کتاب (with keheh) and كتابا (spec M3-21, AC1).
    Kitab,
    /// INVOICE, invoice and Invoices (spec M3-21, AC1).
    Invoice,
    /// Near misses: محمود, caffeine, band, مرجان, invitation.
    NearMiss,
}

/// The sessions of the corpus, and the row ids of its planted rows.
#[derive(Debug, Clone)]
pub struct Corpus {
    /// Server 1's `default` session: the group and its filler.
    pub main: SessionKey,
    /// Server 1's `work` session.
    pub work: SessionKey,
    /// Server 2's `default` session.
    pub second: SessionKey,
    /// Every row but the filler, by kind.
    pub planted: Vec<(Tag, MessagePk)>,
}

impl Corpus {
    /// The row ids of the planted rows of these kinds.
    pub fn pks(&self, tags: &[Tag]) -> std::collections::BTreeSet<MessagePk> {
        self.planted
            .iter()
            .filter(|(tag, _)| tags.contains(tag))
            .map(|(_, pk)| *pk)
            .collect()
    }
}

/// The group every main-session row is in.
pub fn group() -> ChatId {
    ChatId::parse("120363000000000002@g.us").expect("a valid group id")
}

/// The chat server 2's rows are in.
pub fn elsewhere() -> ChatId {
    contact("15550003333")
}

/// A fixed server id: `n` as a 26-digit ULID.
pub fn server_id(n: u8) -> ServerId {
    format!("{n:026}")
        .parse()
        .expect("26 digits are a valid ULID")
}

/// The id of sender `n`, a contact.
pub fn sender_id(n: usize) -> ChatId {
    contact(&format!("1555000{:04}", n % SENDERS.len()))
}

fn contact(number: &str) -> ChatId {
    ChatId::parse(&format!("{number}@c.us")).expect("digits are a valid contact id")
}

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
        // Both fit: n is a small count, and the rest is below it.
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        usize::try_from(self.next() % n).unwrap_or(0)
    }
}

struct Row {
    tag: Tag,
    message: Message,
    sender: Option<&'static str>,
}

/// Adds a text message from the next sender in turn.
fn push(rows: &mut Vec<Row>, tag: Tag, session: &SessionKey, chat: &ChatId, ts: i64, body: &str) {
    let n = rows.len();
    let id = MessageId::parse(&format!("false_{chat}_C{n:06}")).expect("a valid message id");
    rows.push(Row {
        tag,
        message: Message {
            session: session.clone(),
            chat_id: chat.clone(),
            id,
            temp_id: None,
            sender_id: Some(sender_id(n)),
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
        },
        sender: Some(SENDERS[n % SENDERS.len()]),
    });
}

fn server(n: u8) -> Server {
    Server {
        id: server_id(n),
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

/// Writes the corpus into `store`, which has no servers yet: servers 1 and
/// 2, the sessions, 10 000 filler messages and the planted rows, shuffled
/// so row ids follow neither timestamps nor kinds, 500 per write operation.
///
/// # Errors
///
/// A [`StoreError`] when a write fails.
pub async fn build(store: &Store) -> Result<Corpus, StoreError> {
    let key = |n: u8, name: &str| SessionKey {
        server: server_id(n),
        name: name.to_owned(),
    };
    let (main, work, second) = (key(1, "default"), key(1, "work"), key(2, "default"));
    {
        let keys = [main.clone(), work.clone(), second.clone()];
        store
            .write(move |conn| {
                servers::insert(conn, &server(1))?;
                servers::insert(conn, &server(2))?;
                for key in keys {
                    sessions::upsert(conn, &session(key))?;
                }
                Ok(())
            })
            .await?;
    }

    let mut rng = Rng(0x5EED_0011_2026_0031);
    let mut rows = Vec::new();
    let minute = |n: usize| i64::try_from(n).unwrap_or(0) * 60;
    for n in 0..FILLER {
        let length = 3 + rng.below(6);
        let body: Vec<&str> = (0..length).map(|_| WORDS[rng.below(WORDS.len())]).collect();
        // About two messages per timestamp, out of order.
        let ts = BASE_TS + minute((n * 7919) % FILLER / 2);
        push(&mut rows, Tag::Filler, &main, &group(), ts, &body.join(" "));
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
        (Tag::Ali, &["سلّم على الجميع", "قال عليّ نعم", "وصل عليّ"]),
        (Tag::Kitab, &["هذا کتاب جديد", "اشتريت كتابا أمس"]),
        (
            Tag::Invoice,
            &[
                "The INVOICE is overdue",
                "invoice sent",
                "Invoices attached",
            ],
        ),
        (
            Tag::MarhabaZwnj,
            &["مر\u{200C}حبا صديقي", "قال مرح\u{200C}با للجميع"],
        ),
        (
            Tag::NearMiss,
            &[
                "محمود هنا",
                "مع محمود",
                "caffeine again",
                "band practice",
                "مرجان",
                "an invitation",
            ],
        ),
    ];
    for (tag, bodies) in planted {
        for body in *bodies {
            let ts = BASE_TS + minute(rng.below(FILLER / 2));
            push(&mut rows, *tag, &main, &group(), ts, body);
        }
    }
    let greetings = ["مرحبا بالجميع", "مـرحبا يا شباب", "مرحباً", "أهلاً و مرحبا"];
    for n in 0..120_usize {
        // 30 timestamps, four messages each: a page of 25 ends inside a
        // run of equal timestamps.
        let ts = BASE_TS + i64::try_from((n * 53) % 120 / 4).unwrap_or(0) * 6000 + 30;
        push(
            &mut rows,
            Tag::Marhaba,
            &main,
            &group(),
            ts,
            greetings[n % greetings.len()],
        );
    }
    for n in 0..5_i64 {
        push(
            &mut rows,
            Tag::MarhabaWork,
            &work,
            &group(),
            BASE_TS + n * 7000,
            "مرحبا من العمل",
        );
    }
    for n in 0..4_i64 {
        push(
            &mut rows,
            Tag::MarhabaSecond,
            &second,
            &elsewhere(),
            BASE_TS + n * 9000,
            "مرحبا من هناك",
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
                    let pk = messages::upsert(conn, &row.message)?;
                    index_message(conn, pk, row.message.body.as_deref(), row.sender)?;
                    Ok((row.tag, pk))
                })
                .collect::<Result<Vec<_>, StoreError>>()
        }));
    }
    let mut planted = Vec::new();
    while let Some(done) = writes.join_next().await {
        let tagged = done.map_err(|_| StoreError::TaskFailed)??;
        planted.extend(tagged.into_iter().filter(|(tag, _)| *tag != Tag::Filler));
    }
    Ok(Corpus {
        main,
        work,
        second,
        planted,
    })
}
