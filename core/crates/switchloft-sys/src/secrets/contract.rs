//! The `SecretStore` contract suite (spec M1-12, AC1). The same cases run
//! against every store: `MemoryStore`, an unlocked `FileStore`, and
//! `KeychainStore` over the `keyring_core` mock store (never the real
//! keychain; see `keychain::tests::real_keychain_round_trip` for that).

use super::test_support::TestDir;
use super::{KeyRef, Secret, SecretStore};

/// A store under test, plus whatever must outlive it (a temp folder).
pub(crate) struct Fixture {
    pub(crate) store: Box<dyn SecretStore>,
    pub(crate) _dir: Option<TestDir>,
}

fn secret(value: &str) -> Secret {
    Secret::new(value.to_owned())
}

fn read(store: &dyn SecretStore, key_ref: &KeyRef) -> Option<String> {
    store
        .get(key_ref)
        .expect("get succeeds")
        .map(|s| s.expose().to_owned())
}

pub(crate) fn put_then_get_returns_secret(fx: Fixture) {
    let key_ref = KeyRef::for_server(&"01JD2V6Q9ZKX3Y8B5N7M4P1R0T");
    fx.store
        .put(&key_ref, &secret("sk-test-123"))
        .expect("put succeeds");
    assert_eq!(read(&*fx.store, &key_ref).as_deref(), Some("sk-test-123"));
    // Values are stored as given: non-ASCII, quotes and long values.
    let tricky = "kéy \"quoted\" \\ مفتاح 🔑 ".repeat(40);
    fx.store
        .put(&key_ref, &secret(&tricky))
        .expect("put succeeds");
    assert_eq!(read(&*fx.store, &key_ref).as_deref(), Some(tricky.as_str()));
}

pub(crate) fn get_missing_returns_none(fx: Fixture) {
    assert_eq!(read(&*fx.store, &KeyRef::for_server(&"never-stored")), None);
}

pub(crate) fn delete_missing_succeeds(fx: Fixture) {
    let key_ref = KeyRef::for_server(&"never-stored");
    fx.store
        .delete(&key_ref)
        .expect("deleting a missing entry succeeds");
    fx.store.delete(&key_ref).expect("and again");
}

pub(crate) fn delete_removes_entry(fx: Fixture) {
    let key_ref = KeyRef::for_server(&"srv-delete");
    fx.store.put(&key_ref, &secret("v")).expect("put");
    fx.store.delete(&key_ref).expect("delete");
    assert_eq!(read(&*fx.store, &key_ref), None);
    fx.store
        .delete(&key_ref)
        .expect("deleting it again succeeds");
}

pub(crate) fn put_overwrites_existing_entry(fx: Fixture) {
    let key_ref = KeyRef::for_server(&"srv-overwrite");
    fx.store.put(&key_ref, &secret("first")).expect("put");
    fx.store
        .put(&key_ref, &secret("second"))
        .expect("overwrite");
    assert_eq!(read(&*fx.store, &key_ref).as_deref(), Some("second"));
}

pub(crate) fn entries_are_isolated_per_key_ref(fx: Fixture) {
    let a = KeyRef::for_server(&"srv-a");
    let b = KeyRef::for_server(&"srv-b");
    fx.store.put(&a, &secret("value-a")).expect("put a");
    fx.store.put(&b, &secret("value-b")).expect("put b");
    assert_eq!(read(&*fx.store, &a).as_deref(), Some("value-a"));
    assert_eq!(read(&*fx.store, &b).as_deref(), Some("value-b"));
    fx.store.delete(&a).expect("delete a");
    assert_eq!(read(&*fx.store, &a), None);
    assert_eq!(read(&*fx.store, &b).as_deref(), Some("value-b"));
}

/// One `#[test]` per contract case for the store `$make` builds.
macro_rules! secret_store_contract {
    ($store:ident, $make:expr) => {
        mod $store {
            use super::*;

            #[test]
            fn put_then_get_returns_secret() {
                super::put_then_get_returns_secret($make);
            }

            #[test]
            fn get_missing_returns_none() {
                super::get_missing_returns_none($make);
            }

            #[test]
            fn delete_missing_succeeds() {
                super::delete_missing_succeeds($make);
            }

            #[test]
            fn delete_removes_entry() {
                super::delete_removes_entry($make);
            }

            #[test]
            fn put_overwrites_existing_entry() {
                super::put_overwrites_existing_entry($make);
            }

            #[test]
            fn entries_are_isolated_per_key_ref() {
                super::entries_are_isolated_per_key_ref($make);
            }
        }
    };
}

secret_store_contract!(
    memory,
    Fixture {
        store: Box::new(crate::secrets::MemoryStore::default()),
        _dir: None,
    }
);

#[cfg(feature = "file-fallback")]
secret_store_contract!(file, {
    let dir = TestDir::new("contract-file");
    let store =
        crate::secrets::FileStore::with_kdf_params(dir.path(), crate::secrets::file::TEST_KDF);
    store
        .unlock(&Secret::new("contract passphrase".to_owned()))
        .expect("unlock");
    Fixture {
        store: Box::new(store),
        _dir: Some(dir),
    }
});

secret_store_contract!(
    keychain_mock,
    Fixture {
        store: Box::new(crate::secrets::KeychainStore::with_credential_store(
            keyring_core::mock::Store::new().expect("the mock store builds"),
        )),
        _dir: None,
    }
);
