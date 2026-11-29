//! An in-memory store for tests in every crate (spec M1-12, R8). Built only
//! for this crate's tests and with the `test-util` feature.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

use super::{KeyRef, Secret, SecretError, SecretStore};

/// Secrets in a map in memory, for tests. Nothing is persisted; values are
/// wiped from memory when they are replaced or the store is dropped.
///
/// Only with the `test-util` feature, which other crates turn on in their
/// `[dev-dependencies]` entry for `switchloft-sys`, never in
/// `[dependencies]`: the app would lose every key when it quits. The app's
/// store comes from [`open`](super::open).
#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<KeyRef, Zeroizing<String>>>,
}

impl MemoryStore {
    fn entries(&self) -> MutexGuard<'_, HashMap<KeyRef, Zeroizing<String>>> {
        // A panic while the lock was held can't leave the map half-written
        // (every change is a single insert or remove), so a poisoned lock is
        // safe to use.
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryStore")
            .field("entries", &self.entries().len())
            .finish()
    }
}

impl SecretStore for MemoryStore {
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        self.entries()
            .insert(key_ref.clone(), Zeroizing::new(secret.expose().to_owned()));
        Ok(())
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        Ok(self
            .entries()
            .get(key_ref)
            .map(|value| Secret::new(value.as_str().to_owned())))
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        self.entries().remove(key_ref);
        Ok(())
    }
}
