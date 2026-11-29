//! The OS keychain store (spec M1-12, R2): macOS Keychain, Windows Credential
//! Manager or the Linux Secret Service, through `keyring` 4.2.0.

use std::fmt;
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry, Error as KeyringError};
use zeroize::Zeroize;

use super::{KeyRef, KeychainErrorKind, SERVICE, Secret, SecretError, SecretStore};

/// Secrets in the OS keychain, under the service `app.switchloft.Switchloft`
/// with the [`KeyRef`] as the account name.
///
/// Every call blocks on the keychain (and on D-Bus on Linux). Clones share
/// the same platform store.
#[derive(Clone)]
pub struct KeychainStore {
    store: Arc<CredentialStore>,
}

impl KeychainStore {
    /// The platform keychain, if one is reachable. On Linux this connects to
    /// the Secret Service over D-Bus, so it can block. The platform store is
    /// chosen once per process; later calls return the same answer, a
    /// failure included: a Secret Service that starts later is not used
    /// until the app restarts.
    ///
    /// # Errors
    ///
    /// [`SecretError::Unavailable`] when no platform keychain is reachable
    /// (on Linux: no session bus, or no Secret Service on it).
    pub fn platform() -> Result<Self, SecretError> {
        // `keyring` (feature `v1`) builds the platform store once per process
        // and installs it as keyring-core's default store. On Linux that
        // connects to the Secret Service, so an error here means none is
        // reachable.
        if let Err(err) = keyring::Entry::store_status() {
            report_unavailable(err);
            return Err(SecretError::Unavailable);
        }
        keyring_core::get_default_store()
            .map(Self::with_credential_store)
            .ok_or(SecretError::Unavailable)
    }

    /// A keychain store over a given credential store (tests use the
    /// `keyring_core` mock store, never the real keychain).
    pub(crate) fn with_credential_store(store: Arc<CredentialStore>) -> Self {
        Self { store }
    }

    /// The keychain entry for `key_ref`: service `app.switchloft.Switchloft`,
    /// account `waha-api-key/<server id>`.
    fn entry(&self, key_ref: &KeyRef, op: &'static str) -> Result<Entry, SecretError> {
        Entry::new_in_store(&self.store, SERVICE, key_ref.as_str())
            .map_err(|err| failure(key_ref, op, err))
    }
}

impl fmt::Debug for KeychainStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeychainStore")
            .field("vendor", &self.store.vendor())
            .finish()
    }
}

impl SecretStore for KeychainStore {
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        self.entry(key_ref, "put")?
            .set_password(secret.expose())
            .map_err(|err| failure(key_ref, "put", err))
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        match self.entry(key_ref, "get")?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(err) => Err(failure(key_ref, "get", err)),
        }
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        match self.entry(key_ref, "delete")?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(err) => Err(failure(key_ref, "delete", err)),
        }
    }
}

/// Logs why no OS keychain is reachable: the kind as a warning, and the
/// platform's message at debug level. Starting the store involves no secret
/// and no key reference, and the message (no session bus, no Secret Service,
/// a sandbox) is the only clue to why the app fell back to the secrets file.
fn report_unavailable(err: &KeyringError) {
    tracing::warn!(kind = %kind_of(err), "no OS keychain is reachable");
    tracing::debug!(error = %err, "the OS keychain failed to start");
}

/// Turns a keychain error into a [`SecretError`] that holds only the key
/// reference and a kind, and logs the same. The error itself is dropped
/// unlogged: its payload can hold the secret's bytes (`BadEncoding`,
/// `BadDataFormat`), platform messages, or entries whose `Debug` shows the
/// secret (`Ambiguous`).
fn failure(key_ref: &KeyRef, op: &'static str, err: KeyringError) -> SecretError {
    let kind = kind_of(&err);
    wipe(err);
    tracing::warn!(key_ref = %key_ref, kind = %kind, op, "keychain operation failed");
    SecretError::Keychain {
        key_ref: key_ref.clone(),
        kind,
    }
}

/// The kind of a keychain error, without its payload.
fn kind_of(err: &KeyringError) -> KeychainErrorKind {
    match err {
        KeyringError::NoStorageAccess(_) => KeychainErrorKind::AccessDenied,
        KeyringError::PlatformFailure(_) => KeychainErrorKind::Platform,
        KeyringError::BadEncoding(_) => KeychainErrorKind::BadEncoding,
        KeyringError::BadDataFormat(..) => KeychainErrorKind::BadData,
        KeyringError::BadStoreFormat(_) => KeychainErrorKind::BadStore,
        KeyringError::TooLong(..) => KeychainErrorKind::TooLong,
        KeyringError::Invalid(..) => KeychainErrorKind::Invalid,
        KeyringError::Ambiguous(_) => KeychainErrorKind::Ambiguous,
        KeyringError::NoDefaultStore => KeychainErrorKind::NoStore,
        KeyringError::NotSupportedByStore(_) => KeychainErrorKind::Unsupported,
        // `NoEntry` is handled by the callers; the enum is non-exhaustive.
        _ => KeychainErrorKind::Other,
    }
}

/// Wipes byte payloads that can hold the secret before the error is dropped.
fn wipe(err: KeyringError) {
    match err {
        KeyringError::BadEncoding(mut bytes) | KeyringError::BadDataFormat(mut bytes, _) => {
            bytes.zeroize();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use keyring_core::Error as KeyringError;
    use keyring_core::mock;

    use super::super::test_support::LogCapture;
    use super::super::{KeychainErrorKind, SERVICE};
    use super::*;

    const LEAKY: &str = "sk-live-LEAK-9876543210";

    fn mock_pair() -> (Arc<CredentialStore>, KeychainStore) {
        let store: Arc<CredentialStore> = mock::Store::new().expect("the mock store builds");
        (
            Arc::clone(&store),
            KeychainStore::with_credential_store(store),
        )
    }

    fn inject(store: &Arc<CredentialStore>, key_ref: &KeyRef, error: KeyringError) {
        let entry = keyring_core::Entry::new_in_store(store, SERVICE, key_ref.as_str())
            .expect("mock entry");
        entry
            .as_any()
            .downcast_ref::<mock::Cred>()
            .expect("a mock credential")
            .set_error(error);
    }

    #[test]
    fn keychain_store_uses_service_name_and_key_ref_account() {
        let (raw, store) = mock_pair();
        let key_ref = KeyRef::for_server(&"01JD2V6Q9ZKX3Y8B5N7M4P1R0T");
        store
            .put(&key_ref, &Secret::new("the-key".to_owned()))
            .expect("put");
        let entry = keyring_core::Entry::new_in_store(
            &raw,
            "app.switchloft.Switchloft",
            "waha-api-key/01JD2V6Q9ZKX3Y8B5N7M4P1R0T",
        )
        .expect("entry");
        assert_eq!(entry.get_password().expect("stored"), "the-key");
    }

    /// A clone is another handle on the same platform store, and its errors
    /// compare equal to the original's.
    #[test]
    fn cloned_keychain_store_shares_entries_and_errors_compare() {
        let (raw, store) = mock_pair();
        let clone = store.clone();
        let key_ref = KeyRef::for_server(&"srv-clone");
        store
            .put(&key_ref, &Secret::new("shared".to_owned()))
            .expect("put");
        assert_eq!(
            clone
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("shared")
        );

        inject(&raw, &key_ref, KeyringError::PlatformFailure("x".into()));
        let err = clone.delete(&key_ref).expect_err("the injected error");
        assert_eq!(
            err,
            SecretError::Keychain {
                key_ref: key_ref.clone(),
                kind: KeychainErrorKind::Platform,
            }
        );
        assert_eq!(err.clone(), err);
    }

    #[test]
    fn keychain_errors_map_to_kinds_without_payloads() {
        let (raw, store) = mock_pair();
        let key_ref = KeyRef::for_server(&"srv-errors");
        // An entry whose Debug (in Ambiguous) would print the secret's bytes.
        let other = keyring_core::Entry::new_in_store(&raw, SERVICE, "other").expect("entry");
        other.set_password(LEAKY).expect("set");
        let cases: Vec<(KeyringError, KeychainErrorKind)> = vec![
            (
                KeyringError::NoStorageAccess(format!("locked: {LEAKY}").into()),
                KeychainErrorKind::AccessDenied,
            ),
            (
                KeyringError::PlatformFailure(format!("failed: {LEAKY}").into()),
                KeychainErrorKind::Platform,
            ),
            (
                KeyringError::BadEncoding(LEAKY.as_bytes().to_vec()),
                KeychainErrorKind::BadEncoding,
            ),
            (
                KeyringError::BadDataFormat(
                    LEAKY.as_bytes().to_vec(),
                    format!("bad: {LEAKY}").into(),
                ),
                KeychainErrorKind::BadData,
            ),
            (
                KeyringError::BadStoreFormat(format!("store: {LEAKY}")),
                KeychainErrorKind::BadStore,
            ),
            (
                KeyringError::TooLong(LEAKY.to_owned(), 8),
                KeychainErrorKind::TooLong,
            ),
            (
                KeyringError::Invalid(LEAKY.to_owned(), LEAKY.to_owned()),
                KeychainErrorKind::Invalid,
            ),
            (
                KeyringError::Ambiguous(vec![
                    keyring_core::Entry::new_in_store(&raw, SERVICE, "other").expect("entry"),
                ]),
                KeychainErrorKind::Ambiguous,
            ),
            (KeyringError::NoDefaultStore, KeychainErrorKind::NoStore),
            (
                KeyringError::NotSupportedByStore(LEAKY.to_owned()),
                KeychainErrorKind::Unsupported,
            ),
        ];
        let bytes = format!("{:?}", LEAKY.as_bytes());
        let bytes_inner = bytes
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        for (error, kind) in cases {
            let label = format!("{error:?}");
            // put, get and delete each map the same way.
            for op in ["put", "get", "delete"] {
                inject(&raw, &key_ref, clone_error(&error, &raw));
                let result = match op {
                    "put" => store.put(&key_ref, &Secret::new("v".to_owned())),
                    "get" => store.get(&key_ref).map(|_| ()),
                    _ => store.delete(&key_ref),
                };
                let err = result.expect_err("the injected error fails the call");
                match &err {
                    SecretError::Keychain {
                        key_ref: got,
                        kind: got_kind,
                    } => {
                        assert_eq!(got, &key_ref, "{op} {label}");
                        assert_eq!(*got_kind, kind, "{op} {label}");
                    }
                    other => panic!("{op} {label}: expected a keychain error, got {other:?}"),
                }
                for text in [err.to_string(), format!("{err:?}")] {
                    assert!(!text.contains(LEAKY), "{op} {label}: {text}");
                    assert!(!text.contains(&bytes_inner), "{op} {label}: {text}");
                }
            }
        }
    }

    /// `keyring_core::Error` is not `Clone`; rebuild the same variant.
    fn clone_error(error: &KeyringError, raw: &Arc<CredentialStore>) -> KeyringError {
        match error {
            KeyringError::NoStorageAccess(e) => KeyringError::NoStorageAccess(e.to_string().into()),
            KeyringError::PlatformFailure(e) => KeyringError::PlatformFailure(e.to_string().into()),
            KeyringError::BadEncoding(b) => KeyringError::BadEncoding(b.clone()),
            KeyringError::BadDataFormat(b, e) => {
                KeyringError::BadDataFormat(b.clone(), e.to_string().into())
            }
            KeyringError::BadStoreFormat(s) => KeyringError::BadStoreFormat(s.clone()),
            KeyringError::TooLong(s, n) => KeyringError::TooLong(s.clone(), *n),
            KeyringError::Invalid(a, b) => KeyringError::Invalid(a.clone(), b.clone()),
            KeyringError::Ambiguous(_) => KeyringError::Ambiguous(vec![
                keyring_core::Entry::new_in_store(raw, SERVICE, "other").expect("entry"),
            ]),
            KeyringError::NoDefaultStore => KeyringError::NoDefaultStore,
            KeyringError::NotSupportedByStore(s) => KeyringError::NotSupportedByStore(s.clone()),
            other => panic!("no clone for {other:?}"),
        }
    }

    /// When the keychain can't start, the platform's reason (no session
    /// bus, no Secret Service, a sandbox) is the only clue to why the app
    /// fell back to the secrets file. No secret or key reference is
    /// involved at startup, so it is logged, at debug level only.
    #[test]
    fn unavailable_keychain_logs_the_platform_reason_at_debug() {
        let logs = LogCapture::default();
        logs.run(|| {
            report_unavailable(&KeyringError::PlatformFailure(
                "org.freedesktop.DBus.Error.ServiceUnknown: no secrets service".into(),
            ));
        });
        let text = logs.text();
        let reason: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("ServiceUnknown"))
            .collect();
        assert_eq!(reason.len(), 1, "the reason is logged once: {text}");
        assert!(reason[0].starts_with("DEBUG"), "{text}");
        assert!(
            text.lines()
                .any(|line| line.starts_with("WARN") && line.contains("platform failure")),
            "the warning names the kind: {text}"
        );
    }

    #[test]
    fn missing_entry_is_none_on_get_and_ok_on_delete() {
        let (_raw, store) = mock_pair();
        let key_ref = KeyRef::for_server(&"srv-missing");
        assert!(store.get(&key_ref).expect("get").is_none());
        store.delete(&key_ref).expect("delete of a missing entry");
        store
            .put(&key_ref, &Secret::new("v".to_owned()))
            .expect("put");
        store.delete(&key_ref).expect("delete");
        store.delete(&key_ref).expect("second delete");
        assert!(store.get(&key_ref).expect("get").is_none());
    }

    /// AC2: round-trips a secret through the real OS keychain. Ignored because
    /// it writes to the user's keychain (and an unsigned macOS test binary may
    /// show an access prompt). Run it by hand:
    /// `cd core && cargo test -p switchloft-sys --lib -- --ignored --exact secrets::keychain::tests::real_keychain_round_trip`
    #[test]
    #[ignore = "writes to the real OS keychain; run by hand (spec M1-12, AC2)"]
    fn real_keychain_round_trip() {
        struct Cleanup<'a>(&'a KeychainStore, &'a KeyRef);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = self.0.delete(self.1);
            }
        }

        let store = KeychainStore::platform().expect("a reachable OS keychain");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let key_ref =
            KeyRef::for_server(&format!("switchloft-test-{}-{nanos}", std::process::id()));
        let _cleanup = Cleanup(&store, &key_ref);

        assert!(store.get(&key_ref).expect("get before put").is_none());
        store
            .put(&key_ref, &Secret::new("first-value".to_owned()))
            .expect("put");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("first-value")
        );
        store
            .put(&key_ref, &Secret::new("second-value".to_owned()))
            .expect("overwrite");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("second-value")
        );
        store.delete(&key_ref).expect("delete");
        assert!(store.get(&key_ref).expect("get after delete").is_none());
        store.delete(&key_ref).expect("delete of a missing entry");
        eprintln!("real keychain round trip ok: {store:?}, account {key_ref}");
    }
}
