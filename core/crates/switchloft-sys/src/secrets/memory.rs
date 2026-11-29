//! An in-memory store for tests in every crate (spec M1-12, R8).

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use zeroize::Zeroizing;

use super::{KeyRef, Secret, SecretError, SecretStore};

/// Secrets in a map in memory, for tests. Nothing is persisted; values are
/// wiped from memory when they are replaced or the store is dropped.
#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<KeyRef, Zeroizing<String>>>,
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // RED stub: no entry count yet.
        f.write_str("MemoryStore")
    }
}

impl SecretStore for MemoryStore {
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        // RED stub.
        let _ = (key_ref, secret, &self.entries);
        Ok(())
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        // RED stub.
        let _ = key_ref;
        Ok(None)
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        // RED stub.
        let _ = key_ref;
        Ok(())
    }
}
