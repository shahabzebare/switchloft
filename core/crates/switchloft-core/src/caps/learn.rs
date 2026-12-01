//! Learned capabilities, and where they are kept between runs (spec R5–R7).

use std::collections::{BTreeMap, HashMap};
use std::future::{self, Future};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use switchloft_store::{Store, StoreError};
use waha_types::{Engine, ServerId, WahaVersion};

use super::{Action, ServerFacts};

/// What a call taught the app about an action on one server (spec R5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Learned {
    /// The call worked, so an `Unknown` action is there after all.
    Supported,
    /// The server answered "not implemented" (`ApiError::Unsupported`, a
    /// 501), or a 404 that the caller knows means a missing route.
    Unsupported,
}

/// The answers learned on one server, tagged with the engine and version
/// they were learned on (spec R6). A set with another engine or version
/// than the server's current one is stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedSet {
    engine: Engine,
    version: Option<WahaVersion>,
    answers: BTreeMap<Action, Learned>,
}

impl LearnedSet {
    /// An empty set tagged with the server's engine and version.
    pub(crate) fn new(server: &ServerFacts) -> Self {
        Self {
            engine: server.engine,
            version: server.version.clone(),
            answers: BTreeMap::new(),
        }
    }

    /// Records `learned` for `action`, replacing an earlier answer.
    pub(crate) fn insert(&mut self, action: Action, learned: Learned) {
        self.answers.insert(action, learned);
    }

    /// The set as stored in `settings`.
    pub(crate) fn to_json(&self) -> Value {
        Value::Null
    }

    /// The set in a stored value. `None` when the value has the wrong
    /// shape.
    pub(crate) fn from_json(_value: &Value) -> Option<Self> {
        None
    }
}

/// Why learned answers couldn't be read or saved.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CapsError {
    /// The store failed.
    #[error("learned capabilities could not be read or saved")]
    Store(#[from] StoreError),
}

/// Where learned answers are kept between runs (spec R6, R7).
///
/// The registry calls it only from [`Caps::load`](super::Caps::load) and
/// [`Caps::learn`](super::Caps::learn), never from `can`.
pub trait LearnedStore: Send + Sync {
    /// The set saved for `server`, if any.
    fn load(
        &self,
        server: ServerId,
    ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send;

    /// Saves `set` for `server`, replacing the earlier one.
    fn save(
        &self,
        server: ServerId,
        set: LearnedSet,
    ) -> impl Future<Output = Result<(), CapsError>> + Send;
}

/// Keeps learned answers in memory only. Clones share the same sets.
#[derive(Debug, Clone, Default)]
pub struct MemoryLearnedStore {
    sets: Arc<Mutex<HashMap<ServerId, LearnedSet>>>,
}

impl MemoryLearnedStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl LearnedStore for MemoryLearnedStore {
    fn load(
        &self,
        _server: ServerId,
    ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
        future::ready(Ok(None))
    }

    fn save(
        &self,
        _server: ServerId,
        _set: LearnedSet,
    ) -> impl Future<Output = Result<(), CapsError>> + Send {
        future::ready(Ok(()))
    }
}

/// Keeps learned answers in the store's `settings` table, under
/// `caps.learned.<server id>` (spec R7).
#[derive(Debug, Clone)]
pub struct SettingsLearnedStore {
    store: Store,
}

impl SettingsLearnedStore {
    /// Learned answers in `store`.
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

impl LearnedStore for SettingsLearnedStore {
    fn load(
        &self,
        _server: ServerId,
    ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
        let _ = &self.store;
        future::ready(Ok(None))
    }

    fn save(
        &self,
        _server: ServerId,
        _set: LearnedSet,
    ) -> impl Future<Output = Result<(), CapsError>> + Send {
        future::ready(Ok(()))
    }
}

/// A stored value's set.
fn decode_stored(
    _stored: Result<Option<Value>, StoreError>,
) -> Result<Option<LearnedSet>, CapsError> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;
    use switchloft_store::repo::settings;
    use waha_types::Tier;

    use super::*;
    use crate::caps::{Capability, Caps, Reason};

    const YES: Capability = Capability::Yes;
    const UNKNOWN: Capability = Capability::Unknown;
    const LEARNED_NO: Capability = Capability::No(Reason::LearnedUnsupported);

    static FOLDERS: AtomicUsize = AtomicUsize::new(0);

    /// A fresh folder under the system temp folder, never in the repo,
    /// removed on drop. Removal errors are ignored: on Windows the store's
    /// writer thread can hold the files for a moment after the store is
    /// dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "switchloft-core-caps-{name}-{}-{}",
                std::process::id(),
                FOLDERS.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creates the temp folder");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn server_id() -> ServerId {
        "00000000000000000000000007".parse().expect("a valid ULID")
    }

    fn facts(engine: Engine, version: &str) -> ServerFacts {
        ServerFacts {
            id: server_id(),
            engine,
            version: Some(WahaVersion::parse(version).expect("a CalVer version")),
            tier: Tier::Core,
        }
    }

    /// WEBJS: PinMessage is ✓ and MessageCapping is `?`.
    fn webjs(version: &str) -> ServerFacts {
        facts(Engine::Webjs, version)
    }

    fn key() -> String {
        format!("caps.learned.{}", server_id())
    }

    async fn open(dir: &TempDir) -> Store {
        Store::open(dir.path()).await.expect("opens the store")
    }

    async fn raw(store: &Store) -> Option<Value> {
        store
            .read(|conn| settings::get(conn, &key()))
            .await
            .expect("reads the setting")
    }

    /// A fresh registry that has loaded `facts` from `store`.
    async fn loaded(store: &impl LearnedStore, facts: &ServerFacts) -> Caps {
        let caps = Caps::new();
        caps.load(store, facts).await.expect("loads");
        caps
    }

    /// Learns PinMessage Unsupported and MessageCapping Supported on
    /// `facts`.
    async fn learn_two(store: &impl LearnedStore, facts: &ServerFacts) {
        let caps = loaded(store, facts).await;
        caps.learn(store, facts, Action::PinMessage, Learned::Unsupported)
            .await
            .expect("learns pin");
        caps.learn(store, facts, Action::MessageCapping, Learned::Supported)
            .await
            .expect("learns capping");
    }

    #[test]
    fn learned_set_round_trips_through_json() {
        let server = webjs("2026.10.1");
        let mut set = LearnedSet::new(&server);
        set.insert(Action::PinMessage, Learned::Unsupported);
        set.insert(Action::MessageCapping, Learned::Supported);
        let value = set.to_json();
        assert_eq!(
            value,
            json!({
                "engine": "WEBJS",
                "version": "2026.10.1",
                "learned": { "pin_message": "unsupported", "message_capping": "supported" }
            })
        );
        assert_eq!(LearnedSet::from_json(&value), Some(set));

        let unversioned = ServerFacts {
            version: None,
            ..facts(Engine::Gows, "2026.10.1")
        };
        let empty = LearnedSet::new(&unversioned);
        assert_eq!(
            empty.to_json(),
            json!({ "engine": "GOWS", "version": null, "learned": {} })
        );
        assert_eq!(LearnedSet::from_json(&empty.to_json()), Some(empty));
    }

    /// A stored value that isn't JSON counts as no set, so the next save
    /// replaces it; other store errors are errors.
    #[test]
    fn a_setting_that_is_not_json_counts_as_no_set() {
        let corrupt = decode_stored(Err(StoreError::Corrupt {
            table: "settings",
            column: "value_json",
        }));
        assert!(matches!(corrupt, Ok(None)), "{corrupt:?}");
        let gone = decode_stored(Err(StoreError::WriterGone));
        assert!(
            matches!(gone, Err(CapsError::Store(StoreError::WriterGone))),
            "{gone:?}"
        );
        let mut set = LearnedSet::new(&webjs("2026.10.1"));
        set.insert(Action::PinMessage, Learned::Unsupported);
        let stored = decode_stored(Ok(Some(set.to_json())));
        assert!(
            matches!(&stored, Ok(Some(decoded)) if *decoded == set),
            "{stored:?}"
        );
    }

    /// AC5, R7: a learned answer survives reopening the store.
    #[tokio::test]
    async fn settings_store_learned_answer_survives_a_reopen() {
        let dir = TempDir::new("survives");
        let server = webjs("2026.10.1");
        let store = open(&dir).await;
        learn_two(&SettingsLearnedStore::new(store.clone()), &server).await;
        drop(store);

        let store = open(&dir).await;
        let caps = loaded(&SettingsLearnedStore::new(store), &server).await;
        assert_eq!(caps.can(&server, None, Action::PinMessage), LEARNED_NO);
        assert_eq!(caps.can(&server, None, Action::MessageCapping), YES);
    }

    /// AC5, R6: after a version change the answers are gone from the
    /// store, not only hidden: loading the old version again finds none.
    #[tokio::test]
    async fn settings_store_version_change_clears_learned_answers() {
        let dir = TempDir::new("version-change");
        let old = webjs("2026.10.1");
        let new = webjs("2026.11.1");
        let store = open(&dir).await;
        learn_two(&SettingsLearnedStore::new(store.clone()), &old).await;
        drop(store);

        let store = open(&dir).await;
        let learned = SettingsLearnedStore::new(store.clone());
        let control = loaded(&learned, &old).await;
        assert_eq!(control.can(&old, None, Action::PinMessage), LEARNED_NO);

        let upgraded = loaded(&learned, &new).await;
        assert_eq!(upgraded.can(&new, None, Action::PinMessage), YES);
        assert_eq!(upgraded.can(&new, None, Action::MessageCapping), UNKNOWN);
        assert_eq!(
            raw(&store).await,
            Some(json!({ "engine": "WEBJS", "version": "2026.11.1", "learned": {} }))
        );

        let downgraded = loaded(&learned, &old).await;
        assert_eq!(downgraded.can(&old, None, Action::PinMessage), YES);
        assert_eq!(downgraded.can(&old, None, Action::MessageCapping), UNKNOWN);
    }

    /// R6: an engine change clears the learned answers too.
    #[tokio::test]
    async fn settings_store_engine_change_clears_learned_answers() {
        let dir = TempDir::new("engine-change");
        let before = webjs("2026.10.1");
        let after = facts(Engine::Wpp, "2026.10.1");
        let store = open(&dir).await;
        let learned = SettingsLearnedStore::new(store.clone());
        learn_two(&learned, &before).await;
        let control = loaded(&learned, &before).await;
        assert_eq!(control.can(&before, None, Action::MessageCapping), YES);

        let switched = loaded(&learned, &after).await;
        assert_eq!(switched.can(&after, None, Action::MessageCapping), UNKNOWN);
        assert_eq!(
            raw(&store).await,
            Some(json!({ "engine": "WPP", "version": "2026.10.1", "learned": {} }))
        );
        let back = loaded(&learned, &before).await;
        assert_eq!(back.can(&before, None, Action::PinMessage), YES);
    }

    /// R7: the setting's key and value.
    #[tokio::test]
    async fn settings_store_writes_engine_version_and_answers_under_caps_learned_key() {
        let dir = TempDir::new("key");
        let store = open(&dir).await;
        learn_two(
            &SettingsLearnedStore::new(store.clone()),
            &webjs("2026.10.1"),
        )
        .await;
        assert_eq!(
            raw(&store).await,
            Some(json!({
                "engine": "WEBJS",
                "version": "2026.10.1",
                "learned": { "pin_message": "unsupported", "message_capping": "supported" }
            }))
        );
    }

    /// R7: unknown action names and values are skipped, and a value of
    /// the wrong shape counts as no set.
    #[tokio::test]
    async fn settings_store_ignores_unknown_actions_and_malformed_values() {
        let dir = TempDir::new("malformed");
        let store = open(&dir).await;
        let learned = SettingsLearnedStore::new(store.clone());
        let server = webjs("2026.10.1");
        let write = |value: Value| store.write(move |conn| settings::set(conn, &key(), &value));

        write(json!({
            "engine": "WEBJS", "version": "2026.10.1", "extra": true,
            "learned": {
                "pin_message": "unsupported", "teleport": "unsupported",
                "message_capping": "maybe", "star_message": 7
            }
        }))
        .await
        .expect("writes");
        let caps = loaded(&learned, &server).await;
        assert_eq!(caps.can(&server, None, Action::PinMessage), LEARNED_NO);
        assert_eq!(caps.can(&server, None, Action::MessageCapping), UNKNOWN);
        assert_eq!(caps.can(&server, None, Action::StarMessage), YES);

        for wrong in [
            json!("text"),
            json!(null),
            json!([1]),
            json!({ "engine": "WEBJS", "version": "2026.10.1" }),
            json!({ "engine": 5, "version": "2026.10.1", "learned": { "pin_message": "unsupported" } }),
            json!({ "engine": "WEBJS", "version": "latest", "learned": { "pin_message": "unsupported" } }),
            json!({ "engine": "WEBJS", "version": 2026, "learned": { "pin_message": "unsupported" } }),
            json!({ "engine": "WEBJS", "version": "2026.10.1", "learned": ["pin_message"] }),
        ] {
            write(wrong.clone()).await.expect("writes");
            let caps = loaded(&learned, &server).await;
            assert_eq!(caps.can(&server, None, Action::PinMessage), YES, "{wrong}");
        }
    }
}
