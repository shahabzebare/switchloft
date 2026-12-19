//! What lists and events do to the `sessions` table, on a real `store.db`
//! (spec M1-15, test plan). The same over real sockets is in
//! `servers/tests/live.rs`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use switchloft_store::repo::chats::{self, Chat, ChatFilter};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::{Store, StoreError};
use tokio::sync::{mpsc, oneshot};
use waha_api::{ClientConfig, SessionDto};
use waha_types::{Engine, ServerId, SessionStatusBody, Tier, WahaVersion};

use super::calls::{Answer, Heard};
use super::*;
use crate::caps::{Capability, Reason};

// ---- The harness -----------------------------------------------------------

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop. Removal errors
/// are ignored: on Windows the store can hold the files for a moment after it
/// is dropped.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A store with one server, and what its sessions become.
struct Db {
    store: Store,
    server: ServerId,
    _dir: Option<TempDir>,
}

impl Db {
    async fn new() -> Self {
        let dir = TempDir(std::env::temp_dir().join(format!(
            "switchloft-core-sessions-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        )));
        std::fs::create_dir_all(&dir.0).expect("creates the temp folder");
        let db = Self {
            store: Store::open(&dir.0).await.expect("opens"),
            server: ServerId::new(),
            _dir: Some(dir),
        };
        db.add_server(db.server).await;
        db
    }

    /// A second server in the same store. It must not outlive this one.
    async fn another_server(&self) -> Self {
        let other = Self {
            store: self.store.clone(),
            server: ServerId::new(),
            _dir: None,
        };
        other.add_server(other.server).await;
        other
    }

    async fn add_server(&self, id: ServerId) {
        let row = Server {
            id,
            name: "Test".to_owned(),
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
        };
        self.write(move |conn| servers::insert(conn, &row)).await;
    }

    async fn write<T: Send + 'static>(
        &self,
        op: impl FnOnce(&WriteConn<'_>) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        self.store.write(op).await.expect("writes")
    }

    fn key(&self, name: &str) -> SessionKey {
        SessionKey {
            server: self.server,
            name: name.to_owned(),
        }
    }

    /// Stores a list an admin key got from the server.
    async fn list(&self, listed: Value) -> Vec<UiEvent> {
        self.reconcile(listed, true).await
    }

    async fn reconcile(&self, listed: Value, is_whole_list: bool) -> Vec<UiEvent> {
        let listed = serde_json::from_value(listed).expect("a list of sessions");
        let server = self.server;
        self.write(move |conn| reconcile(conn, server, listed, is_whole_list))
            .await
    }

    /// Stores a `session.status` event of `default`, sent at `at`.
    async fn status(&self, at: i64, payload: Value) -> Option<UiEvent> {
        self.status_with_me(at, payload, None).await
    }

    async fn status_with_me(&self, at: i64, payload: Value, me: Option<Value>) -> Option<UiEvent> {
        let body: SessionStatusBody = serde_json::from_value(payload).expect("a payload");
        let me = me.map(self::me);
        let report = status::StatusReport::new(self.key("default"), at, &body, me.as_ref());
        self.write(move |conn| status::store(conn, report)).await
    }

    async fn account(&self, me: Value) -> Option<UiEvent> {
        let (key, me) = (self.key("default"), self::me(me));
        let account = Account::of(&me).expect("an account");
        self.write(move |conn| status::store_account(conn, &key, &account))
            .await
    }

    async fn rows(&self) -> Vec<Session> {
        let server = self.server;
        self.store
            .read(move |conn| sessions::list_by_server(conn, server))
            .await
            .expect("reads")
    }

    async fn names(&self) -> Vec<String> {
        let rows = self.rows().await;
        rows.into_iter().map(|row| row.key.name).collect()
    }

    /// The `default` session.
    async fn row(&self) -> Session {
        let key = self.key("default");
        self.store
            .read(move |conn| sessions::get(conn, &key))
            .await
            .expect("reads")
            .expect("the session is stored")
    }

    /// Stores a chat of `default`, named after whose it is.
    async fn add_chat(&self, name: &str) {
        let chat = chat_named(self.key("default"), name);
        self.write(move |conn| chats::upsert(conn, &chat)).await;
    }

    /// The names of the chats of `default`, which are the ones in the unified
    /// inbox too.
    async fn chats(&self) -> Vec<String> {
        let mut found = Vec::new();
        for filter in [ChatFilter::Session(self.key("default")), ChatFilter::All] {
            let page = self
                .store
                .read(move |conn| chats::page(conn, &filter, None, 100))
                .await
                .expect("reads");
            let names = page.items.into_iter().filter_map(|stored| stored.chat.name);
            found.push(names.collect::<Vec<_>>());
        }
        assert_eq!(found[0], found[1], "the session's, and all");
        found.swap_remove(0)
    }

    /// What a socket's task does with the server's events, without a
    /// socket. Its client's address is never dialled: only a resync asks the
    /// server, and these tests start none. Keep the receiver: the UI's events
    /// go there.
    fn live(&self) -> (LiveSessions, mpsc::Receiver<UiEvent>) {
        let (sender, events) = mpsc::channel(1024);
        let url = "http://127.0.0.1:9".parse().expect("a URL");
        let client = WahaClient::new(ClientConfig::new(url)).expect("a client");
        let live = LiveSessions::new(
            self.server,
            KeyScope::Admin,
            client,
            Changes::new(self.store.clone(), sender.clone()),
            Normalizer::new(self.store.clone(), sender),
        );
        (live, events)
    }
}

/// Any event of `default` that names this account.
fn event_of(me: Value) -> Envelope {
    Envelope {
        id: "evt_1".to_owned(),
        timestamp: AT,
        event: "presence.update".to_owned(),
        session: "default".to_owned(),
        metadata: None,
        me: Some(self::me(me)),
        engine: None,
        environment: None,
        payload: Event::Unknown {
            event: "presence.update".to_owned(),
            payload: Value::Null,
        },
    }
}

/// A chat with the same friend, whoever the account is.
pub(crate) fn chat_named(session: SessionKey, name: &str) -> Chat {
    Chat {
        session,
        chat_id: ChatId::parse("15550003333@c.us").expect("a chat id"),
        name: Some(name.to_owned()),
        avatar_media: None,
        last_msg_pk: None,
        last_ts: 1,
        unread: 0,
        unread_mentions: 0,
        archived: false,
        pinned: false,
        muted_until: None,
        draft: None,
        raw_json: None,
    }
}

fn me(me: Value) -> MeInfo {
    serde_json::from_value(me).expect("a MeInfo")
}

fn chat(id: &str) -> Option<ChatId> {
    Some(ChatId::parse(id).expect("a chat id"))
}

fn parsed(json: Option<&str>) -> Value {
    serde_json::from_str(json.expect("JSON")).expect("parses")
}

/// One listed session, `default`, with these fields over the plain ones.
fn listed(fields: Value) -> Value {
    let mut session = json!({ "name": "default", "status": "STOPPED", "me": null });
    let object = session.as_object_mut().expect("an object");
    for (name, value) in fields.as_object().expect("an object") {
        object.insert(name.clone(), value.clone());
    }
    json!([session])
}

fn timelock(is_active: bool) -> Value {
    json!({ "enforcementType": "RESTRICT_ALL_COMPANIONS", "isActive": is_active,
            "timeEnforcementEnds": 1_784_477_333 })
}

fn capping(used: i64) -> Value {
    json!({ "cappingStatus": "FIRST_WARNING", "totalQuota": 1000, "usedQuota": used })
}

const ME: &str = "11111111111@c.us";
const ME_LID: &str = "100000000000001@lid";
/// Someone else.
const OTHER: &str = "22222222222@c.us";
const OTHER_LID: &str = "100000000000002@lid";

/// When the events here are sent, in Unix milliseconds.
const AT: i64 = 1_767_225_647_123;

// ---- Lists (R1) ------------------------------------------------------------

/// R1: the status, the typed data, the account, the metadata, the config and
/// its hash. WAHA's answer has no `data`, but `me` has the restrictions that
/// `WORKING` carries (research receiving §4.1).
#[tokio::test]
async fn a_listed_session_is_stored_with_everything_the_server_says() {
    let db = Db::new().await;
    let config = json!({
        "webhooks": [{ "url": "https://example.com", "hmac": { "key": "WEBHOOK-KEY" } }],
        "proxy": { "server": "proxy:3128", "password": "PROXY-PASSWORD" },
        "metadata": { "team": "sales", "crm": "42" }
    });
    let events = db
        .list(listed(json!({
            "status": "WORKING",
            "me": { "id": ME, "lid": ME_LID, "pushName": "Me",
                    "reachoutTimelock": timelock(true), "messageCapping": null },
            "config": config,
            "timestamps": { "activity": 1_700_000_000_000_i64 }
        })))
        .await;

    let row = db.row().await;
    assert_eq!(row.status, SessionStatus::Working);
    assert_eq!(
        parsed(row.status_data_json.as_deref()),
        json!({ "reachoutTimelock": timelock(true) })
    );
    assert_eq!(row.status_at, None, "the list doesn't say since when");
    assert_eq!((&row.me_id, &row.me_lid), (&chat(ME), &chat(ME_LID)));
    assert_eq!(row.me_pushname.as_deref(), Some("Me"));
    assert_eq!(parsed(row.metadata_json.as_deref()), config["metadata"]);
    assert_eq!(parsed(row.config_json.as_deref()), config);
    assert_eq!(row.config_hash.as_deref().map(str::len), Some(64));
    assert_eq!(
        row.last_activity_at, None,
        "WAHA doesn't document the unit of timestamps.activity"
    );

    let [UiEvent::SessionUpsert { session }] = &events[..] else {
        panic!("one upsert: {events:?}");
    };
    assert_eq!(
        *session,
        SessionView {
            key: row.key.clone(),
            status: SessionStatus::Working,
            data: StatusData::from_parts(
                &SessionStatus::Working,
                Some(json!({ "reachoutTimelock": timelock(true) }))
            ),
            status_at: None,
            me_id: row.me_id.clone(),
            me_lid: row.me_lid.clone(),
            me_pushname: row.me_pushname.clone(),
            metadata_json: row.metadata_json.clone(),
            color: Some(0),
            last_activity_at: None,
        }
    );
}

/// Design note: SHA-256 of the JSON with sorted keys, so that the same config
/// has the same hash however WAHA orders it.
#[tokio::test]
async fn the_config_hash_is_the_sha_256_of_the_config_with_sorted_keys() {
    let hash = async |config: &str| {
        let db = Db::new().await;
        let config: Value = serde_json::from_str(config).expect("parses");
        db.list(listed(json!({ "config": config }))).await;
        db.row().await.config_hash
    };
    // printf '{"debug":false,"futureSection":{"a":[2,1],"b":null},"metadata":{"k":"v"}}' | shasum -a 256
    let expected = "75e8a8517f50f0014fada92d9197b9ffe4c896a0bc045cf874ac4bdddf9ab073";
    for same in [
        r#"{"debug":false,"futureSection":{"a":[2,1],"b":null},"metadata":{"k":"v"}}"#,
        r#"{"metadata":{"k":"v"},"futureSection":{"b":null,"a":[2,1]},"debug":false}"#,
    ] {
        assert_eq!(hash(same).await.as_deref(), Some(expected), "{same}");
    }
    let other = r#"{"debug":false,"futureSection":{"a":[1,2],"b":null},"metadata":{"k":"v"}}"#;
    assert_ne!(hash(other).await.as_deref(), Some(expected));
}

/// R1 with R9: a resync that finds everything as it was is silent.
#[tokio::test]
async fn the_same_list_again_changes_nothing() {
    let db = Db::new().await;
    let sessions = listed(json!({
        "status": "WORKING",
        "me": { "id": ME, "lid": ME_LID, "pushName": "Me", "messageCapping": capping(640) },
        "config": { "metadata": { "a": "1" } }
    }));
    assert_eq!(db.list(sessions.clone()).await.len(), 1);
    let before = db.row().await;
    assert_eq!(db.list(sessions).await, []);
    assert_eq!(db.row().await, before);
}

/// AC2 (R1): with an admin key, a session that isn't listed is gone. A scoped
/// key sees one session, so its answer says nothing about the others.
#[tokio::test]
async fn a_session_that_is_not_listed_is_deleted_only_from_a_whole_list() {
    let db = Db::new().await;
    let two = json!([{ "name": "default", "status": "STOPPED" },
                     { "name": "sales", "status": "STOPPED" }]);
    db.list(two.clone()).await;
    let one = json!([{ "name": "sales", "status": "STOPPED" }]);
    assert_eq!(db.reconcile(one.clone(), false).await, []);
    assert_eq!(db.names().await, ["default", "sales"]);
    assert_eq!(
        db.list(one).await,
        [UiEvent::SessionRemoved {
            session: db.key("default")
        }]
    );
    assert_eq!(db.names().await, ["sales"]);
}

/// Deleting reaches no other server, also when it has a session of that name.
#[tokio::test]
async fn a_list_says_nothing_about_another_servers_sessions() {
    let db = Db::new().await;
    db.list(listed(json!({}))).await;
    let other = db.another_server().await;
    other.list(listed(json!({}))).await;
    assert_eq!(db.list(json!([])).await.len(), 1);
    assert_eq!(db.names().await, [""; 0]);
    assert_eq!(other.names().await, ["default"]);
}

/// Gotcha 9 (research sessions §10): a stopped session has no `me`. The app
/// goes on showing whose it is.
#[tokio::test]
async fn a_stopped_session_keeps_the_last_known_account() {
    let db = Db::new().await;
    let account = json!({ "id": ME, "lid": ME_LID, "pushName": "Me" });
    db.list(listed(json!({ "status": "WORKING", "me": account })))
        .await;
    let events = db.list(listed(json!({ "me": null }))).await;
    let row = db.row().await;
    assert_eq!((&row.me_id, &row.me_lid), (&chat(ME), &chat(ME_LID)));
    assert_eq!(row.me_pushname.as_deref(), Some("Me"));
    assert_eq!(row.status, SessionStatus::Stopped);
    assert!(
        matches!(&events[..], [UiEvent::SessionStatus { status, .. }]
            if *status == SessionStatus::Stopped),
        "only the status changed: {events:?}"
    );
}

/// A list has no `data`. While the status is the one an event brought, what
/// came with it still stands: a ban's reason and when it began, which is when
/// its countdown starts. With another status it is out of date.
#[tokio::test]
async fn a_listed_status_keeps_the_data_of_the_same_status_only() {
    let db = Db::new().await;
    let failed = json!({ "status": "FAILED", "data": { "reason": {
        "event": "TemporaryBan", "Code": 101, "Expire": 86_400_000_000_000_i64 } } });
    db.status(AT, failed).await;
    let before = db.row().await;
    assert!(before.status_data_json.is_some());
    assert_eq!(db.list(listed(json!({ "status": "FAILED" }))).await, []);
    assert_eq!(db.row().await, before);

    db.list(listed(json!({ "status": "STARTING" }))).await;
    let row = db.row().await;
    assert_eq!(row.status, SessionStatus::Starting);
    assert_eq!((row.status_data_json, row.status_at), (None, None));
}

/// A restriction that `me` no longer has is over.
#[tokio::test]
async fn a_listed_working_session_has_the_restrictions_me_has_now() {
    let db = Db::new().await;
    db.status(
        AT,
        json!({ "status": "WORKING", "data": { "reachoutTimelock": timelock(true) } }),
    )
    .await;
    db.list(listed(json!({
        "status": "WORKING",
        "me": { "id": ME, "reachoutTimelock": null, "messageCapping": null }
    })))
    .await;
    assert_eq!(db.row().await.status_data_json, None);
}

/// R11: round-robin over every server, in the order the sessions come. A
/// known session keeps its color.
#[tokio::test]
async fn new_sessions_get_the_six_colors_in_turn() {
    let db = Db::new().await;
    let names = |range: std::ops::Range<u8>| -> Value {
        range
            .map(|n| json!({ "name": format!("s{n}"), "status": "STOPPED" }))
            .collect()
    };
    let colors = async |db: &Db| -> Vec<Option<u8>> {
        db.rows().await.into_iter().map(|row| row.color).collect()
    };
    db.list(names(0..4)).await;
    assert_eq!(colors(&db).await, [0, 1, 2, 3].map(Some));
    db.list(names(0..8)).await;
    assert_eq!(colors(&db).await, [0, 1, 2, 3, 4, 5, 0, 1].map(Some));

    let other = db.another_server().await;
    other.status(AT, json!({ "status": "STARTING" })).await;
    assert_eq!(colors(&other).await, [Some(2)], "it goes on from there");
}

// ---- session.status (R3, R4) -------------------------------------------------

/// R3: the status, its data and the time of the event, for a session nobody
/// has heard of too.
#[tokio::test]
async fn a_status_event_stores_the_status_its_data_and_its_time() {
    let db = Db::new().await;
    let account = json!({ "id": ME, "lid": ME_LID, "pushName": "Me" });
    let event = db
        .status_with_me(
            AT,
            json!({ "status": "WORKING", "data": { "messageCapping": capping(640) } }),
            Some(account),
        )
        .await;
    let row = db.row().await;
    assert_eq!(
        (&row.status, row.status_at),
        (&SessionStatus::Working, Some(AT))
    );
    assert_eq!(
        parsed(row.status_data_json.as_deref()),
        json!({ "messageCapping": capping(640) })
    );
    assert_eq!((&row.me_id, &row.me_lid), (&chat(ME), &chat(ME_LID)));
    assert_eq!(row.color, Some(0));
    assert_eq!(
        event,
        Some(UiEvent::SessionUpsert {
            session: SessionView::of(&row)
        })
    );

    let event = db.status(AT + 1, json!({ "status": "STOPPED" })).await;
    assert_eq!(
        event,
        Some(UiEvent::SessionStatus {
            session: row.key.clone(),
            status: SessionStatus::Stopped,
            data: StatusData::None,
            status_at: Some(AT + 1),
        })
    );
    assert_eq!(
        db.row().await,
        Session {
            status: SessionStatus::Stopped,
            status_data_json: None,
            status_at: Some(AT + 1),
            ..row
        },
        "and nothing else"
    );
}

/// AC3 (R3): WAHA before 2026.1.2 sends events twice (gotcha 12), and while a
/// server's URL or key changes, both sockets can bring the same one.
#[tokio::test]
async fn an_event_handled_twice_changes_nothing() {
    let db = Db::new().await;
    let scan = json!({ "status": "SCAN_QR_CODE" });
    assert!(db.status(AT, scan.clone()).await.is_some());
    let before = db.row().await;
    assert_eq!(db.status(AT, scan).await, None);
    assert_eq!(db.row().await, before);
}

/// AC3 (R3): the socket brings events in order, but a second socket can be
/// behind the first.
#[tokio::test]
async fn an_older_event_is_ignored() {
    let db = Db::new().await;
    db.status(AT, json!({ "status": "WORKING" })).await;
    let before = db.row().await;
    assert_eq!(
        db.status(AT - 1, json!({ "status": "STARTING" })).await,
        None
    );
    assert_eq!(db.row().await, before);

    // Two changes in the same millisecond: the later one counts.
    db.status(AT, json!({ "status": "STOPPED" })).await;
    assert_eq!(db.row().await.status, SessionStatus::Stopped);
}

/// Once a list shows another status than the last event, that event's time
/// means nothing any more. A server whose clock was set back would otherwise
/// be ignored until it catches up.
#[tokio::test]
async fn after_a_list_with_another_status_any_event_counts() {
    let db = Db::new().await;
    db.status(AT, json!({ "status": "WORKING" })).await;
    db.list(listed(json!({ "status": "STOPPED" }))).await;
    db.status(AT - 3_600_000, json!({ "status": "STARTING" }))
        .await;
    let row = db.row().await;
    assert_eq!(
        (row.status, row.status_at),
        (SessionStatus::Starting, Some(AT - 3_600_000))
    );
}

/// AC4 (R4): `WORKING` again is an update of its data, for the UI too.
#[tokio::test]
async fn working_after_working_updates_only_the_data() {
    let db = Db::new().await;
    db.list(listed(json!({
        "status": "WORKING", "me": { "id": ME, "lid": ME_LID, "pushName": "Me" },
        "config": { "debug": true, "metadata": { "a": "1" } }
    })))
    .await;
    let before = db.row().await;
    let data = json!({ "reachoutTimelock": timelock(true) });
    let event = db
        .status(AT, json!({ "status": "WORKING", "data": data }))
        .await;
    let row = db.row().await;
    assert_eq!(parsed(row.status_data_json.as_deref()), data);
    assert_eq!(
        event,
        Some(UiEvent::SessionStatus {
            session: row.key.clone(),
            status: SessionStatus::Working,
            data: StatusData::from_parts(&SessionStatus::Working, Some(data)),
            status_at: Some(AT),
        })
    );
    assert_eq!(
        Session {
            status_data_json: None,
            status_at: None,
            ..row
        },
        before,
        "nothing else"
    );
}

/// A `WORKING` event names only the restriction that changed, and `me` on the
/// same event has both (research receiving §4.1). Neither may hide the other.
/// What the event itself says wins.
#[tokio::test]
async fn a_restriction_that_only_me_has_is_not_lost() {
    let db = Db::new().await;
    let me = |used: i64| {
        Some(
            json!({ "id": ME, "reachoutTimelock": timelock(true), "messageCapping": capping(used) }),
        )
    };
    let stored = async |db: &Db| parsed(db.row().await.status_data_json.as_deref());
    db.status_with_me(
        AT,
        json!({ "status": "WORKING", "data": { "reachoutTimelock": timelock(false) } }),
        me(640),
    )
    .await;
    assert_eq!(
        stored(&db).await,
        json!({ "reachoutTimelock": timelock(false), "messageCapping": capping(640) })
    );
    db.status_with_me(
        AT + 1,
        json!({ "status": "WORKING", "data": null }),
        me(641),
    )
    .await;
    assert_eq!(
        stored(&db).await,
        json!({ "reachoutTimelock": timelock(true), "messageCapping": capping(641) })
    );
    db.status_with_me(AT + 2, json!({ "status": "STOPPED" }), me(641))
        .await;
    assert_eq!(
        db.row().await.status_data_json,
        None,
        "no WORKING, no limit"
    );
}

/// Data this build can't type is stored as it came, for a later build.
#[tokio::test]
async fn unknown_statuses_and_data_are_stored_as_they_came() {
    let db = Db::new().await;
    let data = json!({ "wakeAt": 1_800_000_000 });
    let event = db
        .status(AT, json!({ "status": "HIBERNATING", "data": data }))
        .await;
    let row = db.row().await;
    assert_eq!(row.status.as_str(), "HIBERNATING");
    assert_eq!(parsed(row.status_data_json.as_deref()), data);
    let Some(UiEvent::SessionUpsert { session }) = event else {
        panic!("{event:?}");
    };
    assert_eq!(session.data, StatusData::None, "it could be anything");
}

// ---- me (R5) -------------------------------------------------------------------

/// AC4 (R5): another account, or another name for the same one.
#[tokio::test]
async fn a_changed_me_updates_the_account_and_nothing_else() {
    let db = Db::new().await;
    db.status(AT, json!({ "status": "WORKING" })).await;
    let before = db.row().await;
    let event = db
        .account(json!({ "id": ME, "lid": ME_LID, "pushName": "Me" }))
        .await;
    let row = db.row().await;
    assert_eq!(
        row,
        Session {
            me_id: chat(ME),
            me_lid: chat(ME_LID),
            me_pushname: Some("Me".to_owned()),
            ..before
        }
    );
    assert_eq!(
        event,
        Some(UiEvent::SessionUpsert {
            session: SessionView::of(&row)
        })
    );
    let again = json!({ "id": ME, "lid": ME_LID, "pushName": "Me" });
    assert_eq!(db.account(again).await, None, "nothing new");

    db.account(json!({ "id": ME, "lid": ME_LID, "pushName": "New name" }))
        .await;
    assert_eq!(db.row().await.me_pushname.as_deref(), Some("New name"));
}

/// Some events leave the LID or the name out (research sessions §4.11). For
/// the same account they stay what they were; another account has its own.
#[tokio::test]
async fn a_me_without_a_lid_keeps_it_for_the_same_account_only() {
    let db = Db::new().await;
    db.status(AT, json!({ "status": "WORKING" })).await;
    db.account(json!({ "id": ME, "lid": ME_LID, "pushName": "Me" }))
        .await;
    assert_eq!(db.account(json!({ "id": ME })).await, None);
    assert_eq!(db.row().await.me_lid, chat(ME_LID));

    db.account(json!({ "id": OTHER })).await;
    let row = db.row().await;
    assert_eq!((row.me_id, row.me_lid), (chat(OTHER), None));
    assert_eq!(row.me_pushname, None);
}

/// The ids are compared with chat ids (`normalize`), and a chat never names a
/// device. What isn't a chat id is no account.
#[test]
fn the_accounts_ids_have_no_device_number() {
    let account = |value: Value| Account::of(&me(value));
    let with_device = account(json!({ "id": "11111111111:12@s.whatsapp.net",
                                      "lid": "100000000000001:12@lid" }))
    .expect("an account");
    assert_eq!(Some(with_device.id), chat(ME));
    assert_eq!(with_device.lid, chat(ME_LID));
    for (id, expected) in [
        ("11111111111:12@s.whatsapp.net", ME),
        ("100000000000001:12@lid", ME_LID),
    ] {
        let alone = account(json!({ "id": id })).expect("an account");
        assert_eq!((Some(alone.id), alone.lid), (chat(expected), None));
    }
    for id in ["", "11111111111", "a b@c.us", "1@g.us", "status@broadcast"] {
        assert_eq!(account(json!({ "id": id })), None, "{id:?}");
    }
    let odd_lid = account(json!({ "id": ME, "lid": "nonsense" })).expect("an account");
    assert_eq!(odd_lid.lid, None);
}

/// R5 updates a session, R3 is what adds one.
#[tokio::test]
async fn an_account_alone_adds_no_session() {
    let db = Db::new().await;
    assert_eq!(db.account(json!({ "id": ME })).await, None);
    assert_eq!(db.names().await, [""; 0]);
}

/// `me` can name the account by its LID alone. The phone number stays known.
#[tokio::test]
async fn a_me_with_only_the_lid_keeps_the_phone_number() {
    let db = Db::new().await;
    db.status(AT, json!({ "status": "WORKING" })).await;
    db.account(json!({ "id": ME, "lid": ME_LID, "pushName": "Me" }))
        .await;
    assert_eq!(db.account(json!({ "id": ME_LID })).await, None);
    assert_eq!(db.row().await.me_id, chat(ME));

    db.account(json!({ "id": "100000000000002@lid" })).await;
    let row = db.row().await;
    assert_eq!(row.me_id, chat("100000000000002@lid"), "someone else");
    assert_eq!((row.me_lid, row.me_pushname), (None, None));
}

// ---- Another account (spec M1-15b, R2) -------------------------------------------

/// AC2 (M1-15b, R2): whatever says that the session belongs to someone else, a
/// list, a status or any other event, the old chats are gone from view. They
/// come back with their account.
#[tokio::test]
async fn another_account_never_shows_the_old_ones_chats() {
    for way in ["list", "status", "event"] {
        let db = Db::new().await;
        let log_in = async |at: i64, id: &str| {
            let me = json!({ "id": id, "pushName": "Me" });
            match way {
                "list" => {
                    db.list(listed(json!({ "status": "WORKING", "me": me })))
                        .await;
                }
                "status" => {
                    db.status_with_me(at, json!({ "status": "WORKING" }), Some(me))
                        .await;
                }
                _ => {
                    db.account(me).await;
                }
            }
        };
        db.status(AT, json!({ "status": "SCAN_QR_CODE" })).await;
        log_in(AT + 1, ME).await;
        db.add_chat("mine").await;
        assert_eq!(db.chats().await, ["mine"], "{way}");

        log_in(AT + 2, OTHER).await;
        assert_eq!(db.chats().await, [""; 0], "{way}");
        assert_eq!(db.row().await.me_id, chat(OTHER), "{way}");
        db.add_chat("the other's").await;

        log_in(AT + 3, ME).await;
        assert_eq!(db.chats().await, ["mine"], "{way}");
        log_in(AT + 4, OTHER).await;
        assert_eq!(db.chats().await, ["the other's"], "{way}");
    }
}

/// AC2 (M1-15b, R2): a missing or unreadable `me` is not a change, and one
/// account has several names.
#[tokio::test]
async fn the_same_account_or_none_keeps_the_chats() {
    let db = Db::new().await;
    let log_in = |me: Value| db.list(listed(json!({ "status": "WORKING", "me": me })));
    log_in(json!({ "id": ME, "lid": ME_LID })).await;
    db.add_chat("mine").await;
    for me in [
        json!(null),
        json!({ "id": "" }),
        json!({ "id": "nobody" }),
        json!({ "id": "1@g.us" }),
        json!({ "id": ME }),
        json!({ "id": "11111111111:12@s.whatsapp.net" }),
        json!({ "id": ME, "lid": "100000000000001:3@lid" }),
        json!({ "id": ME_LID }),
        json!({ "id": ME_LID, "lid": ME }),
        json!({ "id": ME, "lid": "nonsense" }),
    ] {
        log_in(me.clone()).await;
        assert_eq!(db.chats().await, ["mine"], "{me}");
    }
    for status in ["STOPPED", "STARTING", "SCAN_QR_CODE"] {
        db.status(AT, json!({ "status": status })).await;
        assert_eq!(db.chats().await, ["mine"], "{status}");
    }
}

/// AC2 (M1-15b, R2): the chats outlive the session's row, so the next session
/// of that name finds them. They are shown until it is certain that it is
/// someone else's.
#[tokio::test]
async fn a_session_that_comes_back_shows_the_chats_of_its_own_account_only() {
    for (id, expected) in [
        (Some(ME), &["mine"][..]),
        (None, &["mine"]),
        (Some(OTHER), &[]),
    ] {
        let db = Db::new().await;
        let me = json!({ "id": ME, "lid": ME_LID });
        db.list(listed(json!({ "status": "WORKING", "me": me })))
            .await;
        db.add_chat("mine").await;
        db.list(json!([])).await;
        assert_eq!(db.names().await, [""; 0], "the session is gone");

        let me = id.map(|id| json!({ "id": id }));
        db.list(listed(json!({ "me": me }))).await;
        assert_eq!(db.chats().await, expected, "{id:?}");
    }
}

/// AC2 (M1-15b, R2): `me` can name a returning account by its LID alone,
/// with nothing that pairs it with a phone number in the current account's
/// aliases: the other account's own pair went apart with its chats. The
/// account kept apart has that LID, so it is back.
#[tokio::test]
async fn a_lid_alone_brings_back_the_account_that_has_it() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    let key = db.key("default");
    db.status(AT, json!({ "status": "WORKING" })).await;
    live.on_event(&event_of(json!({ "id": OTHER, "lid": OTHER_LID })))
        .await;
    db.add_chat("the other's").await;
    live.on_event(&event_of(json!({ "id": ME }))).await;
    db.add_chat("mine").await;
    let other_lid = ChatId::parse(OTHER_LID).expect("an id");
    let canonical = live.normalizer.canonical(&key, &other_lid).await;
    assert_eq!(canonical.ok(), Some(other_lid), "the pair went apart");

    while events.try_recv().is_ok() {}
    live.on_event(&event_of(json!({ "id": OTHER_LID }))).await;
    assert_eq!(db.chats().await, ["the other's"]);
    assert_eq!(db.row().await.me_id, chat(OTHER_LID));
    let told: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
    assert!(
        told.iter().any(|event| matches!(event,
            UiEvent::SessionUpsert { session } if session.me_id == chat(OTHER_LID))),
        "the UI reads the chats again: {told:?}"
    );
    live.on_event(&event_of(json!({ "id": ME }))).await;
    assert_eq!(db.chats().await, ["mine"]);
}

/// Whoever stores messages goes by the session's name, also while its row is
/// missing. So the account counts then too, though it adds no session.
#[tokio::test]
async fn an_event_of_a_session_without_a_row_names_its_account_too() {
    let db = Db::new().await;
    db.list(listed(json!({ "me": { "id": ME } }))).await;
    db.add_chat("mine").await;
    db.list(json!([])).await;
    assert_eq!(db.account(json!({ "id": OTHER })).await, None);
    assert_eq!(db.chats().await, [""; 0]);
    assert_eq!(db.names().await, [""; 0]);
}

// ---- What the UI gets (R9) -------------------------------------------------------

/// R9: no secrets. A passkey challenge is one, and stays in the store. The
/// code is there for the user to compare it with the phone.
#[tokio::test]
async fn a_passkey_challenge_is_stored_and_never_sent_to_the_ui() {
    let db = Db::new().await;
    let challenge = json!({ "status": "PASSKEY_REQUIRED", "data": { "challenge": "CHALLENGE" } });
    let odd = json!({ "status": "PASSKEY_REQUIRED", "data": { "challengeV2": "CHALLENGE" } });
    for (at, payload) in [(AT, challenge), (AT + 1, odd)] {
        let event = db.status(at, payload).await.expect("an event");
        let data = match &event {
            UiEvent::SessionUpsert { session } => &session.data,
            UiEvent::SessionStatus { data, .. } => data,
            other => panic!("{other:?}"),
        };
        assert_eq!(*data, StatusData::None);
        let stored = db.row().await.status_data_json.expect("the data");
        assert!(stored.contains("CHALLENGE"));
    }
    let code = json!({ "status": "PASSKEY_CONFIRMATION_REQUIRED", "data": { "code": "1234" } });
    let event = db.status(AT + 2, code).await;
    let Some(UiEvent::SessionStatus { data, .. }) = event else {
        panic!("{event:?}");
    };
    assert_eq!(
        data,
        StatusData::PasskeyConfirmation {
            code: "1234".to_owned()
        }
    );
}

/// R9: the config holds a proxy password and webhook keys, and the metadata
/// anything at all.
#[tokio::test]
async fn an_event_never_prints_the_config_or_the_metadata() {
    let db = Db::new().await;
    let events = db
        .list(listed(json!({ "config": {
            "metadata": { "note": "METADATA-SECRET" },
            "proxy": { "server": "p:1", "password": "PROXY-SECRET" },
            "webhooks": [{ "url": "https://h", "hmac": { "key": "HMAC-SECRET" } }]
        } })))
        .await;
    assert_eq!(events.len(), 1);
    for printed in [format!("{events:?}"), format!("{events:#?}")] {
        assert!(!printed.contains("SECRET"), "{printed}");
    }
    let UiEvent::SessionUpsert { session } = &events[0] else {
        panic!("an upsert");
    };
    assert_eq!(
        parsed(session.metadata_json.as_deref()),
        json!({ "note": "METADATA-SECRET" }),
        "the UI does get it"
    );
}

// ---- Lifecycle answers (spec M2-02) ------------------------------------------------

impl Db {
    /// What `live` does with the answer to `call` on `default`, sent when
    /// `heard` had come about it ([`LiveSessions::heard`]).
    async fn answer(
        &self,
        live: &mut LiveSessions,
        call: Call,
        heard: Heard,
        answer: Result<Answer, ApiError>,
    ) -> Result<(), ApiError> {
        let (reply, _) = oneshot::channel();
        let request = CallRequest {
            name: "default".to_owned(),
            call,
            reply,
        };
        let called = Called {
            request,
            heard,
            answer,
        };
        let (answered, _, result) = live.finish_call(called).await;
        assert_eq!(answered, call);
        result
    }

    /// Whether the store holds the mark of an empty list for the server.
    async fn is_marked(&self) -> bool {
        let server = self.server;
        let reading = self.store.read(move |conn| is_marked_empty(conn, server));
        reading.await.expect("reads")
    }
}

/// A `session.status` event of `default`, sent at `at`.
fn status_event(at: i64, payload: Value) -> Envelope {
    let body = serde_json::from_value(payload).expect("a payload");
    Envelope {
        id: format!("evt_{at}"),
        timestamp: at,
        event: "session.status".to_owned(),
        session: "default".to_owned(),
        metadata: None,
        me: None,
        engine: None,
        environment: None,
        payload: Event::SessionStatus(body),
    }
}

/// `201 SessionDTO` for `default`.
fn session_dto(status: &str, config: Value) -> Answer {
    let dto: SessionDto = serde_json::from_value(json!({
        "name": "default", "status": status, "config": config
    }))
    .expect("a SessionDTO");
    Answer::Session(Box::new(dto))
}

/// Everything the UI has been told and nobody has read.
fn told(events: &mut mpsc::Receiver<UiEvent>) -> Vec<UiEvent> {
    std::iter::from_fn(|| events.try_recv().ok()).collect()
}

/// The statuses of the `SessionUpsert`s in `events`.
fn upserted(events: &[UiEvent]) -> Vec<SessionStatus> {
    let upserts = events.iter().filter_map(|event| match event {
        UiEvent::SessionUpsert { session } => Some(session.status.clone()),
        _ => None,
    });
    upserts.collect()
}

fn forbidden() -> ApiError {
    ApiError::Forbidden {
        message: None,
        trace_id: None,
    }
}

/// R3 (design notes: unit tests for compat selection): a server without the
/// per-session routes starts and stops through the deprecated ones. The
/// others have none that keeps the session, and the registry says No to them
/// before a request is made.
#[test]
fn only_start_and_stop_fall_back_to_the_deprecated_routes() {
    let too_old = Capability::No(Reason::VersionTooOld {
        min: WahaVersion::V2024_9_1,
    });
    for routes in [Capability::Yes, Capability::Unknown] {
        assert_eq!(Call::of(SessionAction::Start, &routes), Call::Start);
        assert_eq!(Call::of(SessionAction::Stop, &routes), Call::Stop);
    }
    assert_eq!(Call::of(SessionAction::Start, &too_old), Call::CompatStart);
    assert_eq!(Call::of(SessionAction::Stop, &too_old), Call::CompatStop);
    for routes in [Capability::Yes, too_old] {
        assert_eq!(Call::of(SessionAction::Restart, &routes), Call::Restart);
        for purge_apps in [false, true] {
            let logout = SessionAction::Logout { purge_apps };
            assert_eq!(Call::of(logout, &routes), Call::Logout { purge_apps });
        }
        assert_eq!(Call::of(SessionAction::Delete, &routes), Call::Delete);
    }
}

/// R7: the status and the config of the answer are stored, and the UI hears
/// a `SessionUpsert`. The answer has no `me`, and the account stays
/// (design notes).
#[tokio::test]
async fn an_answer_stores_the_status_and_the_config_and_keeps_the_account() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    let me = json!({ "id": ME, "lid": ME_LID, "pushName": "Me" });
    db.list(listed(
        json!({ "status": "WORKING", "me": me, "config": { "debug": false } }),
    ))
    .await;
    db.add_chat("mine").await;
    told(&mut events);

    let config = json!({ "debug": true, "metadata": { "team": "sales" } });
    let answer = session_dto("STOPPED", config.clone());
    let heard = live.heard("default");
    let result = db.answer(&mut live, Call::Stop, heard, Ok(answer)).await;
    assert!(result.is_ok(), "{result:?}");

    let row = db.row().await;
    assert_eq!(row.status, SessionStatus::Stopped);
    assert_eq!((row.status_data_json, row.status_at), (None, None));
    assert_eq!(parsed(row.config_json.as_deref()), config);
    assert_eq!(row.config_hash.map(|hash| hash.len()), Some(64));
    assert_eq!(
        parsed(row.metadata_json.as_deref()),
        json!({ "team": "sales" })
    );
    assert_eq!(row.me_id, chat(ME));
    assert_eq!(row.me_lid, chat(ME_LID));
    assert_eq!(row.me_pushname.as_deref(), Some("Me"));
    assert_eq!(db.chats().await, ["mine"]);
    let told = told(&mut events);
    assert_eq!(upserted(&told), [SessionStatus::Stopped], "{told:?}");
    assert!(
        matches!(&told[..], [UiEvent::SessionUpsert { session }] if session.me_id == chat(ME)),
        "{told:?}"
    );
}

/// R7: the same status keeps what came with it and when. The UI hears a
/// `SessionUpsert` even when nothing changed.
#[tokio::test]
async fn an_answer_with_the_same_status_keeps_its_data_and_its_time() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    let working = json!({ "status": "WORKING", "data": { "reachoutTimelock": timelock(true) } });
    live.on_event(&status_event(AT, working)).await;
    let before = db.row().await;
    told(&mut events);

    for _ in 0..2 {
        let answer = session_dto("WORKING", json!({}));
        let heard = live.heard("default");
        let result = db.answer(&mut live, Call::Restart, heard, Ok(answer)).await;
        assert!(result.is_ok(), "{result:?}");
        let row = db.row().await;
        assert_eq!(row.status_at, Some(AT));
        assert_eq!(row.status_data_json, before.status_data_json);
        assert_eq!(upserted(&told(&mut events)), [SessionStatus::Working]);
    }
}

/// R7: a status that came after the request was sent is at least as new as
/// the answer, so the answer leaves it, and stores only the config. Without
/// that, an answer that is slow to come could take a QR code away.
#[tokio::test]
async fn an_answer_never_overwrites_a_status_that_came_after_its_request() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    live.on_event(&status_event(AT, json!({ "status": "STOPPED" })))
        .await;
    let heard = live.heard("default");
    live.on_event(&status_event(AT + 5, json!({ "status": "SCAN_QR_CODE" })))
        .await;
    told(&mut events);

    let config = json!({ "debug": true });
    let answer = session_dto("STARTING", config.clone());
    let result = db.answer(&mut live, Call::Start, heard, Ok(answer)).await;
    assert!(result.is_ok(), "{result:?}");
    let row = db.row().await;
    assert_eq!(row.status, SessionStatus::ScanQrCode);
    assert_eq!(row.status_at, Some(AT + 5));
    assert_eq!(parsed(row.config_json.as_deref()), config);
    assert_eq!(upserted(&told(&mut events)), [SessionStatus::ScanQrCode]);

    // Without a status since, the answer is the newest word.
    let heard = live.heard("default");
    let answer = session_dto("STOPPED", config);
    db.answer(&mut live, Call::Stop, heard, Ok(answer))
        .await
        .expect("stores");
    assert_eq!(db.row().await.status, SessionStatus::Stopped);
}

/// R7 with spec M1-15, R2: a status that waits for a resync came before the
/// request was sent, so it is older than the answer, and never stored over
/// it.
#[tokio::test]
async fn a_status_that_waited_for_a_resync_never_overwrites_a_newer_answer() {
    let db = Db::new().await;
    let (mut live, _events) = db.live();
    live.start_resync().await;
    live.on_event(&status_event(AT, json!({ "status": "STARTING" })))
        .await;
    let heard = live.heard("default");
    let answer = session_dto("STOPPED", json!({}));
    db.answer(&mut live, Call::Stop, heard, Ok(answer))
        .await
        .expect("stores");
    // The client's address has nothing behind it: the list fails.
    let listed = live.listed().await;
    live.finish_resync(listed).await;
    assert_eq!(db.row().await.status, SessionStatus::Stopped);
}

/// R7: an answer for a session that isn't stored yet adds it, and the
/// server's count of sessions changes (spec M1-16).
#[tokio::test]
async fn an_answer_for_a_session_that_is_not_stored_adds_it() {
    let db = Db::new().await;
    let (mut live, _events) = db.live();
    let answer = session_dto("STARTING", json!({}));
    let heard = live.heard("default");
    db.answer(&mut live, Call::Start, heard, Ok(answer))
        .await
        .expect("stores");
    assert_eq!(db.names().await, ["default"]);
    assert!(db.row().await.color.is_some());
    assert!(live.take_new_count());
}

/// A failed request changes nothing, and says why.
#[tokio::test]
async fn a_failed_request_changes_nothing() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    db.list(listed(json!({ "status": "WORKING" }))).await;
    let before = db.row().await;
    told(&mut events);
    for call in [Call::Stop, Call::Delete] {
        let heard = live.heard("default");
        let result = db.answer(&mut live, call, heard, Err(forbidden())).await;
        assert!(
            matches!(result, Err(ApiError::Forbidden { .. })),
            "{result:?}"
        );
        assert_eq!(db.row().await, before);
        assert_eq!(told(&mut events), Vec::<UiEvent>::new());
    }
}

/// R8 with spec M1-15b: after a Delete the row is gone, and the count with
/// it. The chats stay with the server, kept by account: they come back only
/// with their own account. A STOPPED that comes late doesn't bring the
/// session back.
#[tokio::test]
async fn a_deleted_session_is_gone_and_a_late_stopped_does_not_bring_it_back() {
    let db = Db::new().await;
    let (mut live, _events) = db.live();
    let me = json!({ "id": ME, "lid": ME_LID });
    db.list(listed(json!({ "status": "WORKING", "me": me })))
        .await;
    db.add_chat("mine").await;

    let heard = live.heard("default");
    db.answer(&mut live, Call::Delete, heard, Ok(Answer::Deleted))
        .await
        .expect("deletes");
    assert_eq!(db.names().await, [""; 0]);
    assert!(live.take_new_count());
    live.on_event(&status_event(AT, json!({ "status": "STOPPED" })))
        .await;
    assert_eq!(db.names().await, [""; 0], "a late STOPPED");

    db.list(listed(json!({ "me": { "id": OTHER } }))).await;
    assert_eq!(db.chats().await, [""; 0], "another account");
    db.list(listed(json!({ "me": { "id": ME } }))).await;
    assert_eq!(db.chats().await, ["mine"], "the same account");
}

/// R8: a list that is on its way when a Delete lands can be older than the
/// Delete, and still name the session. It doesn't bring the row back, and
/// neither does a STOPPED that comes after it.
#[tokio::test]
async fn a_list_on_its_way_when_a_delete_lands_does_not_bring_the_session_back() {
    let db = Db::new().await;
    let (mut live, _events) = db.live();
    db.list(listed(json!({ "status": "WORKING" }))).await;

    live.start_resync().await;
    let heard = live.heard("default");
    db.answer(&mut live, Call::Delete, heard, Ok(Answer::Deleted))
        .await
        .expect("deletes");
    // The server answered before the Delete, with the session. The client's
    // address has nothing behind it, so the request is dropped, and its
    // answer is handed in as the socket's task hands in what `listed` gives.
    live.request = JoinSet::new();
    let older = serde_json::from_value(listed(json!({ "status": "WORKING" })));
    live.finish_resync(Ok(Ok(older.expect("a list")))).await;
    assert_eq!(db.names().await, [""; 0], "the list that was on its way");

    live.on_event(&status_event(AT, json!({ "status": "STOPPED" })))
        .await;
    assert_eq!(db.names().await, [""; 0], "a STOPPED after that list");
}

/// R8: each request runs in a task of its own, so the answers come in any
/// order. A request sent before a Delete, as a Start the server did first but
/// whose 201 came after the Delete's 2xx, has the older answer. It doesn't
/// bring the session back, the UI hears nothing of it, and a STOPPED after it
/// doesn't bring the session back either.
#[tokio::test]
async fn an_answer_to_a_request_sent_before_a_delete_does_not_bring_the_session_back() {
    let calls = [
        Call::Start,
        Call::Stop,
        Call::Restart,
        Call::Logout { purge_apps: false },
    ];
    for call in calls {
        let db = Db::new().await;
        let (mut live, mut events) = db.live();
        db.list(listed(json!({ "status": "WORKING" }))).await;

        // The request is sent, then the Delete. The Delete's answer comes
        // first.
        let sent = live.heard("default");
        let heard = live.heard("default");
        db.answer(&mut live, Call::Delete, heard, Ok(Answer::Deleted))
            .await
            .expect("deletes");
        assert!(live.take_new_count(), "{call:?}");
        told(&mut events);

        let answer = session_dto("STARTING", json!({ "debug": true }));
        let result = db.answer(&mut live, call, sent, Ok(answer)).await;
        assert!(result.is_ok(), "{call:?}: the server did it: {result:?}");
        assert_eq!(db.names().await, [""; 0], "{call:?}: the older answer");
        assert_eq!(told(&mut events), Vec::<UiEvent>::new(), "{call:?}");
        assert!(!live.take_new_count(), "{call:?}");

        live.on_event(&status_event(AT, json!({ "status": "STOPPED" })))
            .await;
        assert_eq!(db.names().await, [""; 0], "{call:?}: a STOPPED after it");
    }
}

/// R8: a request can be out while the socket opens again. Its answer is still
/// older than a Delete that was stored before the reconnect, also once the
/// new list has come.
#[tokio::test]
async fn an_answer_older_than_a_delete_stays_old_after_a_reconnect() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    db.list(listed(json!({ "status": "WORKING" }))).await;
    let sent = live.heard("default");
    let heard = live.heard("default");
    db.answer(&mut live, Call::Delete, heard, Ok(Answer::Deleted))
        .await
        .expect("deletes");

    live.start_resync().await;
    // The client's address has nothing behind it, so the request is dropped,
    // and the list is handed in as the socket's task hands in what `listed`
    // gives.
    live.request = JoinSet::new();
    let others = json!([{ "name": "other", "status": "WORKING", "me": null }]);
    let others = serde_json::from_value(others).expect("a list");
    live.finish_resync(Ok(Ok(others))).await;
    told(&mut events);

    let answer = session_dto("STARTING", json!({}));
    db.answer(&mut live, Call::Start, sent, Ok(answer))
        .await
        .expect("the server did it");
    assert_eq!(db.names().await, ["other"], "the older answer");
    assert_eq!(told(&mut events), Vec::<UiEvent>::new());
}

/// R7 with spec M1-15b, R3: only a Delete makes an answer too old. A session
/// that a list removed comes back with the answer to a request for it, also
/// one sent before that list: the answer shows that the server has it. A
/// STOPPED after it counts again.
#[tokio::test]
async fn an_answer_brings_back_a_session_that_a_list_removed() {
    let db = Db::new().await;
    let (mut live, _events) = db.live();
    db.list(listed(json!({ "status": "WORKING" }))).await;
    let sent = live.heard("default");
    let others = json!([{ "name": "other", "status": "WORKING", "me": null }]);
    let others = serde_json::from_value(others).expect("a list");
    live.finish_resync(Ok(Ok(others))).await;
    assert_eq!(db.names().await, ["other"], "the list removed it");

    let answer = session_dto("STARTING", json!({}));
    db.answer(&mut live, Call::Start, sent, Ok(answer))
        .await
        .expect("stores");
    let mut names = db.names().await;
    names.sort();
    assert_eq!(names, ["default", "other"]);
    live.on_event(&status_event(AT, json!({ "status": "STOPPED" })))
        .await;
    assert_eq!(db.row().await.status, SessionStatus::Stopped);
}

/// Spec M1-15b, R1: a Delete leaves the mark of an empty list as it was. An
/// answer shows a session, as an event does, so the mark goes.
#[tokio::test]
async fn a_delete_keeps_the_empty_list_mark_and_an_answer_drops_it() {
    let db = Db::new().await;
    let (mut live, _events) = db.live();
    db.list(listed(json!({ "status": "WORKING" }))).await;
    live.finish_resync(Ok(Ok(Vec::new()))).await;
    assert!(db.is_marked().await, "the first empty list");
    assert_eq!(db.names().await, ["default"], "keeps the rows");

    let heard = live.heard("default");
    db.answer(&mut live, Call::Delete, heard, Ok(Answer::Deleted))
        .await
        .expect("deletes");
    assert!(db.is_marked().await, "after the delete");

    let heard = live.heard("default");
    let answer = session_dto("STARTING", json!({}));
    db.answer(&mut live, Call::Start, heard, Ok(answer))
        .await
        .expect("stores");
    assert!(!db.is_marked().await, "after an answer");
}

/// The deprecated routes answer nothing worth storing: the events say it.
#[tokio::test]
async fn a_deprecated_route_stores_nothing() {
    let db = Db::new().await;
    let (mut live, mut events) = db.live();
    db.list(listed(json!({ "status": "WORKING" }))).await;
    let before = db.row().await;
    told(&mut events);
    for call in [Call::CompatStart, Call::CompatStop] {
        let heard = live.heard("default");
        db.answer(&mut live, call, heard, Ok(Answer::Sent))
            .await
            .expect("sent");
        assert_eq!(db.row().await, before);
        assert_eq!(told(&mut events), Vec::<UiEvent>::new());
    }
}
