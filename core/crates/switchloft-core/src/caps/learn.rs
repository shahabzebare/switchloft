//! Learned capabilities, and where they are kept between runs (spec R5–R7).
//!
//! [`SettingsLearnedStore`] keeps one setting per server,
//! `caps.learned.<server id>`:
//!
//! ```json
//! {"engine": "GOWS", "version": "2026.10.1", "learned": {"forward": "unsupported"}}
//! ```
//!
//! Decoding is lenient: unknown action names and answers are skipped, and
//! a value of the wrong shape (or text that isn't JSON) counts as no set,
//! which the next save replaces.

use std::collections::{BTreeMap, HashMap};
use std::future::{self, Future};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Map, Value};
use switchloft_store::repo::settings;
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

impl Learned {
    /// The stored name.
    const fn as_str(self) -> &'static str {
        match self {
            Learned::Supported => "supported",
            Learned::Unsupported => "unsupported",
        }
    }

    /// The answer with this stored name, if any.
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "supported" => Some(Learned::Supported),
            "unsupported" => Some(Learned::Unsupported),
            _ => None,
        }
    }
}

/// The answers learned on one server, tagged with the engine and version
/// they were learned on (spec R6). A set with another engine or version
/// than the server's current one is stale.
///
/// Opaque: a [`LearnedStore`] only keeps it and hands it back.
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

    /// Whether the set was learned on the server's current engine and
    /// version.
    pub(crate) fn is_for(&self, server: &ServerFacts) -> bool {
        self.engine == server.engine && self.version == server.version
    }

    /// The answer learned for `action`.
    pub(crate) fn get(&self, action: Action) -> Option<Learned> {
        self.answers.get(&action).copied()
    }

    /// Whether nothing has been learned.
    pub(crate) fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }

    /// Records `learned` for `action`, replacing an earlier answer.
    pub(crate) fn insert(&mut self, action: Action, learned: Learned) {
        self.answers.insert(action, learned);
    }

    /// Adds `newer`'s answers, replacing this set's answers for the same
    /// actions.
    pub(crate) fn extend_from(&mut self, newer: &LearnedSet) {
        self.answers.extend(&newer.answers);
    }

    /// The set as stored in `settings`.
    pub(crate) fn to_json(&self) -> Value {
        let learned: Map<String, Value> = self
            .answers
            .iter()
            .map(|(action, learned)| (action.as_str().to_owned(), learned.as_str().into()))
            .collect();
        serde_json::json!({
            "engine": engine_text(self.engine),
            "version": self.version.as_ref().map(WahaVersion::as_str),
            "learned": learned,
        })
    }

    /// The set in a stored value. `None` when the value has the wrong
    /// shape: not an object, no `engine` text, a `version` that is neither
    /// `null` nor CalVer text, or no `learned` object. Unknown action
    /// names and answers are skipped.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let engine = engine_from_text(value.get("engine")?.as_str()?);
        let version = match value.get("version") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(WahaVersion::parse(text).ok()?),
            Some(_) => return None,
        };
        let answers = value
            .get("learned")?
            .as_object()?
            .iter()
            .filter_map(|(name, learned)| {
                Some((
                    Action::from_name(name)?,
                    Learned::from_name(learned.as_str()?)?,
                ))
            })
            .collect();
        Some(Self {
            engine,
            version,
            answers,
        })
    }
}

/// The stored text for an engine.
fn engine_text(engine: Engine) -> &'static str {
    match engine {
        Engine::Webjs => "WEBJS",
        Engine::Wpp => "WPP",
        Engine::Noweb => "NOWEB",
        Engine::Gows => "GOWS",
        Engine::Unknown => "UNKNOWN",
    }
}

/// The engine for stored text. Text this build doesn't know gives
/// `Unknown`, which never matches a server whose engine is known.
fn engine_from_text(text: &str) -> Engine {
    match text {
        "WEBJS" => Engine::Webjs,
        "WPP" => Engine::Wpp,
        "NOWEB" => Engine::Noweb,
        "GOWS" => Engine::Gows,
        _ => Engine::Unknown,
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
///
/// Sealed: only this crate implements it, because a [`LearnedSet`] can't
/// be built, read or encoded outside it. Use [`MemoryLearnedStore`] or
/// [`SettingsLearnedStore`]. An implementation in another crate doesn't
/// compile:
///
/// ```compile_fail,E0277
/// use std::future::{self, Future};
///
/// use switchloft_core::caps::{CapsError, LearnedSet, LearnedStore};
/// use waha_types::ServerId;
///
/// struct Elsewhere;
///
/// impl LearnedStore for Elsewhere {
///     fn load(
///         &self,
///         _server: ServerId,
///     ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
///         future::ready(Ok(None))
///     }
///
///     fn save(
///         &self,
///         _server: ServerId,
///         _set: LearnedSet,
///     ) -> impl Future<Output = Result<(), CapsError>> + Send {
///         future::ready(Ok(()))
///     }
/// }
/// ```
///
/// Stable rustdoc doesn't check the `E0277` code, so this example would
/// also pass if it broke for another reason, such as a method added to
/// the trait. The test `the_doctests_store_works_once_sealed` in this
/// module keeps the same `Elsewhere` with the seal added: a change to the
/// trait breaks that test, and this example must change with it.
pub trait LearnedStore: sealed::Sealed + Send + Sync {
    /// The set saved for `server`, if any.
    fn load(
        &self,
        server: ServerId,
    ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send;

    /// Saves `set` for `server`, replacing the earlier one.
    ///
    /// A save joins the store's queue by its first poll, or once the
    /// queue has room after that, and saves land in the order they join.
    /// A save whose future is dropped after it joined may still land
    /// later, as with `Store::write`; one dropped before that never lands.
    /// The registry awaits each save as soon as it calls it, while it
    /// holds its lock, and saves again after a save it stopped waiting
    /// for or that failed.
    fn save(
        &self,
        server: ServerId,
        set: LearnedSet,
    ) -> impl Future<Output = Result<(), CapsError>> + Send;
}

/// Seals [`LearnedStore`]: the trait is public, this module isn't, so only
/// this crate can implement it.
pub(crate) mod sealed {
    /// The supertrait that seals [`LearnedStore`](super::LearnedStore).
    pub trait Sealed {}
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

impl sealed::Sealed for MemoryLearnedStore {}

impl LearnedStore for MemoryLearnedStore {
    fn load(
        &self,
        server: ServerId,
    ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
        // A poisoned lock is recovered: each change is one map operation.
        let sets = self.sets.lock().unwrap_or_else(PoisonError::into_inner);
        future::ready(Ok(sets.get(&server).cloned()))
    }

    fn save(
        &self,
        server: ServerId,
        set: LearnedSet,
    ) -> impl Future<Output = Result<(), CapsError>> + Send {
        self.sets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(server, set);
        future::ready(Ok(()))
    }
}

/// Keeps learned answers in the store's `settings` table, under
/// `caps.learned.<server id>` (spec R7).
///
/// The settings table has no link to servers, so `Servers::remove` deletes
/// a removed server's setting itself (spec M1-14, R7).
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

impl sealed::Sealed for SettingsLearnedStore {}

impl LearnedStore for SettingsLearnedStore {
    fn load(
        &self,
        server: ServerId,
    ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
        let key = learned_settings_key(server);
        async move { decode_stored(self.store.read(move |conn| settings::get(conn, &key)).await) }
    }

    fn save(
        &self,
        server: ServerId,
        set: LearnedSet,
    ) -> impl Future<Output = Result<(), CapsError>> + Send {
        let key = learned_settings_key(server);
        let value = set.to_json();
        let write = self
            .store
            .write(move |conn| settings::set(conn, &key, &value));
        async move { write.await.map_err(CapsError::from) }
    }
}

/// What every key of [`learned_settings_key`] starts with.
pub(crate) const LEARNED_SETTINGS_PREFIX: &str = "caps.learned.";

/// The settings key for a server's learned answers.
pub(crate) fn learned_settings_key(server: ServerId) -> String {
    format!("{LEARNED_SETTINGS_PREFIX}{server}")
}

/// A stored value's set. Text that isn't JSON counts as no set, like a
/// value of the wrong shape: the next save replaces it.
fn decode_stored(
    stored: Result<Option<Value>, StoreError>,
) -> Result<Option<LearnedSet>, CapsError> {
    match stored {
        Ok(value) => Ok(value.as_ref().and_then(LearnedSet::from_json)),
        Err(StoreError::Corrupt { .. }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use proptest::prelude::*;
    use serde_json::json;
    use waha_types::Tier;

    use super::*;
    use crate::caps::tests::arb_json;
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

    /// Every engine is stored under WAHA's own name, which the
    /// `waha_types::Engine` decoder reads back, so a stored set never
    /// turns stale because of its engine's name.
    #[test]
    fn every_engine_round_trips_through_json_under_its_waha_name() {
        let engines = [
            Engine::Webjs,
            Engine::Wpp,
            Engine::Noweb,
            Engine::Gows,
            Engine::Unknown,
        ];
        for engine in engines {
            // No wildcard arm: a new `Engine` variant stops this test
            // compiling until it is added to `engines` above.
            match engine {
                Engine::Webjs | Engine::Wpp | Engine::Noweb | Engine::Gows | Engine::Unknown => {}
            }
            let mut set = LearnedSet::new(&ServerFacts {
                engine,
                ..webjs("2026.10.1")
            });
            set.insert(Action::Forward, Learned::Unsupported);
            let value = set.to_json();
            let decoded: Engine =
                serde_json::from_value(value["engine"].clone()).expect("any JSON decodes");
            assert_eq!(decoded, engine, "{value}");
            assert_eq!(LearnedSet::from_json(&value), Some(set), "{value}");
        }
    }

    /// Any learned set.
    fn arb_set() -> impl Strategy<Value = LearnedSet> {
        let engine = prop_oneof![
            Just(Engine::Webjs),
            Just(Engine::Wpp),
            Just(Engine::Noweb),
            Just(Engine::Gows),
            Just(Engine::Unknown),
        ];
        let version = proptest::option::of(
            (0u32..3000, 0u32..20, 0u32..200, any::<bool>()).prop_filter_map(
                "a CalVer version",
                |(year, month, build, pad)| {
                    let text = if pad {
                        format!("{year}.{month:02}.{build}")
                    } else {
                        format!("{year}.{month}.{build}")
                    };
                    WahaVersion::parse(&text).ok()
                },
            ),
        );
        let answers = proptest::collection::btree_map(
            proptest::sample::select(Action::ALL.to_vec()),
            prop_oneof![Just(Learned::Supported), Just(Learned::Unsupported)],
            0..12,
        );
        (engine, version, answers).prop_map(|(engine, version, answers)| LearnedSet {
            engine,
            version,
            answers,
        })
    }

    /// Stored values: the right shape with names and answers that may or
    /// may not be known, or any JSON value at all.
    fn arb_stored_json() -> impl Strategy<Value = Value> {
        let engine = prop_oneof![
            prop_oneof![
                Just("WEBJS"),
                Just("WPP"),
                Just("NOWEB"),
                Just("GOWS"),
                Just("UNKNOWN")
            ]
            .prop_map(Value::from),
            arb_json(),
        ];
        let version = prop_oneof![
            Just(Value::Null),
            (0u32..3000, 0u32..20, 0u32..200)
                .prop_map(|(year, month, build)| Value::from(format!("{year}.{month}.{build}"))),
            arb_json(),
        ];
        let name = prop_oneof![
            proptest::sample::select(Action::ALL.to_vec()).prop_map(|a| a.as_str().to_owned()),
            "\\PC{0,12}",
        ];
        let answer = prop_oneof![
            Just(Value::from("supported")),
            Just(Value::from("unsupported")),
            arb_json(),
        ];
        let learned = prop_oneof![
            proptest::collection::btree_map(name, answer, 0..6)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
            arb_json(),
        ];
        prop_oneof![
            (engine, version, learned).prop_map(|(engine, version, learned)| json!({
                "engine": engine,
                "version": version,
                "learned": learned,
            })),
            arb_json(),
        ]
    }

    proptest! {
        /// Any set comes back from its stored JSON text unchanged.
        #[test]
        fn prop_learned_set_round_trips_through_stored_text(set in arb_set()) {
            let text = serde_json::to_string(&set.to_json())
                .map_err(|e| TestCaseError::fail(e.to_string()))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(LearnedSet::from_json(&value), Some(set));
        }

        /// `from_json` reads a setting the app doesn't control: any value
        /// decodes without a panic, and a set it decodes stores and reads
        /// back as itself.
        #[test]
        fn prop_from_json_never_panics_and_what_it_reads_is_stable(value in arb_stored_json()) {
            if let Some(set) = LearnedSet::from_json(&value) {
                prop_assert_eq!(LearnedSet::from_json(&set.to_json()), Some(set.clone()));
            }
        }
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

    /// The `compile_fail` example on [`LearnedStore`], copied with the
    /// same imports and bodies, plus the one line it leaves out: the seal.
    /// Stable rustdoc doesn't check that example's error code, so if the
    /// trait gained a method or changed a signature, the example would
    /// still pass without proving the seal. This copy then stops
    /// compiling, and the example must be updated with it.
    mod doctest_store {
        use std::future::{self, Future};

        use crate::caps::{CapsError, LearnedSet, LearnedStore};
        use waha_types::ServerId;

        pub(super) struct Elsewhere;

        impl LearnedStore for Elsewhere {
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

        impl crate::caps::learn::sealed::Sealed for Elsewhere {}
    }

    /// The doctest's store is a working `LearnedStore` once sealed, so the
    /// seal is the only thing that example lacks.
    #[tokio::test]
    async fn the_doctests_store_works_once_sealed() {
        let store = doctest_store::Elsewhere;
        let server = webjs("2026.10.1");
        let caps = loaded(&store, &server).await;
        caps.learn(&store, &server, Action::PinMessage, Learned::Unsupported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&server, None, Action::PinMessage), LEARNED_NO);
    }
}
