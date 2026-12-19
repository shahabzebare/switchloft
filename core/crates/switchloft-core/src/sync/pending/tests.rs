//! The pending buffer on its own (spec M3-05, R8, R9). What its hook does in
//! ingest's write is tested with ingest, in `patches/tests.rs`. Time is a fake
//! clock: nothing sleeps.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use waha_types::{Ack, ChatId, ServerId};

use super::*;

/// A wall clock that moves only when a test moves it.
pub(in crate::sync) struct StillClock(Mutex<SystemTime>);

impl StillClock {
    pub(in crate::sync) fn new() -> Arc<Self> {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600);
        Arc::new(Self(Mutex::new(start)))
    }

    pub(in crate::sync) fn advance(&self, by: Duration) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }
}

impl Clock for StillClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sleep(&self, _duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(std::future::ready(()))
    }
}

fn session(name: &str) -> SessionKey {
    SessionKey {
        server: "01JD2V6Q9ZKX3Y8B5N7M4P1R0T"
            .parse::<ServerId>()
            .expect("a ULID"),
        name: name.to_owned(),
    }
}

fn ack(bare: &str) -> Patch {
    let chat = ChatId::parse("22222222222@c.us").expect("a chat");
    Patch::test_ack(chat, bare, Ack::Read)
}

/// R8 (design notes): a session keeps 10,000 patches at most. One more
/// pushes the oldest out, and another session's are left alone.
#[test]
fn a_session_keeps_ten_thousand_patches_and_drops_the_oldest() {
    let pending = Pending::new(StillClock::new());
    let (busy, quiet) = (session("busy"), session("quiet"));
    pending.add(&quiet, ack("QUIET"), false);
    for n in 0..=MAX_WAITING {
        pending.add(&busy, ack(&format!("B{n:05}")), false);
    }
    let waiting = pending.waiting(&busy);
    assert_eq!(waiting.len(), MAX_WAITING);
    assert_eq!(waiting.first().map(String::as_str), Some("B00001"));
    assert_eq!(waiting.last().map(String::as_str), Some("B10000"));
    assert_eq!(pending.waiting(&quiet), ["QUIET"]);
}

/// R8: a patch waits 10 minutes. Exactly 10 minutes later it is still
/// there; a moment after that it is gone.
#[test]
fn a_patch_waits_ten_minutes_and_no_longer() {
    let clock = StillClock::new();
    let pending = Pending::new(Arc::clone(&clock) as Arc<dyn Clock>);
    let key = session("default");
    pending.add(&key, ack("OLD"), false);
    clock.advance(EXPIRY);
    pending.add(&key, ack("NEW"), false);
    assert_eq!(pending.waiting(&key), ["OLD", "NEW"]);
    clock.advance(Duration::from_secs(1));
    pending.add(&key, ack("NEWER"), false);
    assert_eq!(pending.waiting(&key), ["NEW", "NEWER"]);
}

/// R9: a bare id asks for its message once, by the first patch that can
/// ask. One that can't ask doesn't use that up.
#[test]
fn a_bare_id_asks_for_its_message_once() {
    let pending = Pending::new(StillClock::new());
    let key = session("default");
    assert!(pending.add(&key, ack("ONCE"), true), "the first asks");
    assert!(!pending.add(&key, ack("ONCE"), true), "the second doesn't");
    assert!(!pending.add(&key, ack("LATER"), false), "it can't ask");
    assert!(pending.add(&key, ack("LATER"), true), "the first that can");
    assert!(
        pending.add(&session("other"), ack("ONCE"), true),
        "another session asks for its own"
    );
}
