//! Which `@lid`s the server is being asked about, and which it didn't know
//! (spec R7).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;
use waha_types::{ChatId, SessionKey};

use super::NormalizeError;

/// How long a `null` answer counts: the server isn't asked again before.
const UNKNOWN_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// What a lookup found: the canonical id, which is the `@lid` itself when
/// the server doesn't know the phone number.
pub(super) type Found = Result<ChatId, NormalizeError>;

/// One `@lid` of one session. Each account knows its own pairs.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct LookupKey {
    pub(super) session: SessionKey,
    pub(super) lid: ChatId,
}

/// What to do about a `@lid` the store has no pair for.
pub(super) enum Lookup {
    /// The server said less than [`UNKNOWN_FOR`] ago that it doesn't know.
    Unknown,
    /// Someone else is asking. Their answer comes here.
    Pending(watch::Receiver<Option<Found>>),
    /// Nobody is asking: ask, then call [`Lookups::finish`] and send the
    /// answer here.
    New(watch::Sender<Option<Found>>),
}

enum Entry {
    InFlight(watch::Receiver<Option<Found>>),
    Unknown { since: Instant },
}

/// The lookups under way and the recent `null`s. In memory only: after a
/// restart each unknown `@lid` is worth one new question.
#[derive(Default)]
pub(super) struct Lookups(Mutex<HashMap<LookupKey, Entry>>);

impl Lookups {
    /// A poisoned lock is recovered: every change is one map operation.
    fn entries(&self) -> MutexGuard<'_, HashMap<LookupKey, Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Joins the lookup of `key`, or starts one.
    pub(super) fn start(&self, key: &LookupKey) -> Lookup {
        let mut entries = self.entries();
        match entries.get(key) {
            Some(Entry::Unknown { since }) if since.elapsed() < UNKNOWN_FOR => Lookup::Unknown,
            // An error means the task died without an answer. A finished one
            // has replaced or removed its entry.
            Some(Entry::InFlight(answer)) if answer.has_changed().is_ok() => {
                Lookup::Pending(answer.clone())
            }
            _ => {
                let (reply, answer) = watch::channel(None);
                entries.insert(key.clone(), Entry::InFlight(answer));
                Lookup::New(reply)
            }
        }
    }

    /// Ends the lookup of `key`: remembers that the server doesn't know the
    /// `@lid`, or forgets the lookup when it found the phone id (the store
    /// has the pair now) or failed. It also drops the `null`s that are too
    /// old to count.
    pub(super) fn finish(&self, key: &LookupKey, found: &Found) {
        let mut entries = self.entries();
        entries.retain(|_, entry| match entry {
            Entry::InFlight(_) => true,
            Entry::Unknown { since } => since.elapsed() < UNKNOWN_FOR,
        });
        if matches!(found, Ok(ChatId::Lid(_))) {
            let since = Instant::now();
            entries.insert(key.clone(), Entry::Unknown { since });
        } else {
            entries.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use waha_types::ServerId;

    use super::*;

    fn key(lid: &str) -> LookupKey {
        LookupKey {
            session: SessionKey {
                server: ServerId::new(),
                name: "default".to_owned(),
            },
            lid: ChatId::parse(lid).expect("a valid chat id"),
        }
    }

    /// A lookup whose task died must not leave its `@lid` stuck: nobody
    /// would ever answer the callers waiting for it.
    #[tokio::test]
    async fn a_lookup_that_died_can_be_started_again() {
        let lookups = Lookups::default();
        let key = key("100000000000001@lid");
        let Lookup::New(reply) = lookups.start(&key) else {
            panic!("the first one asks");
        };
        assert!(matches!(lookups.start(&key), Lookup::Pending(_)));
        drop(reply);
        assert!(matches!(lookups.start(&key), Lookup::New(_)));
    }

    /// Old `null`s don't pile up: the next finished lookup drops them.
    #[tokio::test(start_paused = true)]
    async fn expired_nulls_are_dropped() {
        let lookups = Lookups::default();
        let (old, new) = (key("100000000000001@lid"), key("100000000000002@lid"));
        lookups.finish(&old, &Ok(old.lid.clone()));
        tokio::time::advance(UNKNOWN_FOR).await;
        lookups.finish(&new, &Ok(new.lid.clone()));
        assert_eq!(lookups.entries().len(), 1);
        assert!(matches!(lookups.start(&new), Lookup::Unknown));
        assert!(matches!(lookups.start(&old), Lookup::New(_)));
    }
}
