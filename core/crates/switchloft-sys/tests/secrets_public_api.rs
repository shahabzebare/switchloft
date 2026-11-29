//! Other crates (switchloft-core's servers module, #34) use the secrets API
//! through these public paths, with `MemoryStore` in their tests (spec M1-12,
//! R8). `MemoryStore` needs the `test-util` feature: like another crate,
//! this crate turns it on in its `[dev-dependencies]`.

use std::sync::Arc;

use switchloft_sys::secrets::{KeyRef, MemoryStore, Secret, SecretError, SecretStore};

#[test]
fn memory_store_is_usable_from_other_crates() {
    let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let key_ref = KeyRef::for_server(&"01JD2V6Q9ZKX3Y8B5N7M4P1R0T");
    assert_eq!(key_ref.as_str(), "waha-api-key/01JD2V6Q9ZKX3Y8B5N7M4P1R0T");

    store
        .put(&key_ref, &Secret::new("sk-public-api".to_owned()))
        .expect("put");
    let read = store.get(&key_ref).expect("get");
    assert_eq!(read.as_ref().map(Secret::expose), Some("sk-public-api"));

    store.delete(&key_ref).expect("delete");
    assert!(store.get(&key_ref).expect("get").is_none());
    store.delete(&key_ref).expect("delete of a missing entry");
}

#[test]
fn errors_are_matchable_from_other_crates() {
    let err: SecretError = SecretError::Locked;
    assert!(matches!(err, SecretError::Locked));
    assert_eq!(
        err.to_string(),
        "the secrets file is locked; unlock it with the passphrase first"
    );
}
