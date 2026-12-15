//! Storage for WAHA API keys (spec M1-12; Plan §4.8, §8).
//!
//! Keys live in the OS keychain: macOS Keychain, Windows Credential Manager or
//! the Linux Secret Service ([`KeychainStore`]). On Linux without a Secret
//! Service, [`open`] returns an encrypted file instead (`FileStore`, built on
//! Linux only), which stays locked until the user's passphrase unlocks it.
//!
//! Threat model and rules:
//! - Secrets never cross the bridge (Plan §2, principle 2). The database keeps
//!   only a [`KeyRef`], which is derived from the server ID, never from the key.
//! - [`Secret`] has no `Display` or `Serialize`, its `Debug` prints
//!   `Secret(***)`, and its memory is wiped on drop. [`Secret::expose`] is the
//!   only way to read it.
//! - Nothing here logs a secret or a passphrase. Errors carry only the
//!   [`KeyRef`] and an error kind; payloads from the keychain library (which
//!   can hold the secret's bytes) are dropped.
//! - Every [`SecretStore`] call blocks (keychain IPC, Argon2, file I/O), so
//!   async code calls it from `tokio::task::spawn_blocking`. A keychain call
//!   can wait as long as the OS shows an access or unlock prompt, so don't
//!   wrap it in a short timeout that would cancel a prompt the user is
//!   answering.
//! - Unsigned macOS dev builds may show a Keychain access prompt on first use.

// The secrets file is built where `open` can use it (Linux with the
// `file-fallback` feature) and in every test build, so its tests run on every
// OS. macOS and Windows always have a keychain, so their builds leave it and
// its crypto crates out.
#[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
mod file;
mod keychain;
// Tests only: this crate's, and other crates' with the `test-util` feature in
// their [dev-dependencies] (spec M1-12, R8).
#[cfg(any(test, feature = "test-util"))]
mod memory;

#[cfg(test)]
mod contract;
#[cfg(test)]
mod test_support;

use std::fmt;
use std::path::Path;

use zeroize::Zeroizing;

#[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
pub use file::FileStore;
pub use keychain::KeychainStore;
#[cfg(any(test, feature = "test-util"))]
pub use memory::MemoryStore;

/// The keychain service name every key is stored under (spec M1-12, R2).
pub(crate) const SERVICE: &str = "app.switchloft.Switchloft";

/// The name of the encrypted secrets file inside the app data folder.
pub(crate) const SECRETS_FILE_NAME: &str = "secrets.enc";

/// A store of API keys, addressed by [`KeyRef`] (spec M1-12, R1).
///
/// Every call blocks; call it from `spawn_blocking` in async code. A
/// keychain call can wait while the OS shows an access or unlock prompt.
pub trait SecretStore: Send + Sync {
    /// Saves `secret` under `key_ref`, replacing any earlier value.
    ///
    /// # Errors
    ///
    /// - [`SecretError::Keychain`]: the OS keychain refused the write.
    /// - [`SecretError::Locked`]: the secrets file is not unlocked, or was
    ///   created again under a passphrase this session doesn't have.
    /// - [`SecretError::Corrupt`]: the secrets file on disk was changed and
    ///   no longer decrypts or parses.
    /// - [`SecretError::TooLarge`]: the secrets file would grow over 1 MiB.
    /// - [`SecretError::Io`]: the secrets file can't be read or written.
    /// - [`SecretError::Crypto`]: the random number generator or the cipher
    ///   failed.
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError>;
    /// Reads the secret under `key_ref`. A missing entry is `Ok(None)`.
    ///
    /// # Errors
    ///
    /// - [`SecretError::Keychain`]: the OS keychain refused the read, or the
    ///   stored value is not valid UTF-8.
    /// - [`SecretError::Locked`], [`SecretError::Corrupt`],
    ///   [`SecretError::Io`], [`SecretError::Crypto`]: the secrets file can't
    ///   be read, as for [`SecretStore::put`].
    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError>;
    /// Deletes the secret under `key_ref`. Deleting a missing entry succeeds.
    ///
    /// # Errors
    ///
    /// The same as [`SecretStore::put`].
    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError>;
}

/// A secret value such as a WAHA API key (spec M1-12, R5).
///
/// It has no `Display`, `Serialize`, `Clone` or `PartialEq`. `Debug` prints
/// `Secret(***)`. The value is wiped from memory on drop.
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Wraps a secret value. The `String` is moved, not copied.
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }

    /// The secret value. Use it only where the key is sent (the HTTP header)
    /// or stored; never log or display it.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// The name a server's API key is stored under: `waha-api-key/<server id>`
/// (spec M1-12, R3), or `waha-api-key/<server id>/2` after the key was
/// changed. It goes into the `servers.key_ref` column instead of the key, so
/// it is built from the server ID only, never from the key.
///
/// A server has two names so that a new key can be stored next to the old
/// one. `servers.key_ref` says which one is in use, and changes in the same
/// write as the URL, so an app that quits or crashes in between never uses
/// the URL with another server's key (#34).
///
/// There is no parser: the stored `servers.key_ref` column (#30) is never
/// read back into a `KeyRef`. Callers recompute both names from the server ID
/// with [`KeyRef::all_for_server`] and compare. So the names must never
/// change: keys already in the keychain or the secrets file under the old
/// name would be orphaned, and no code would find or delete them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyRef(String);

impl KeyRef {
    /// The prefix every key reference starts with. Never change it: stored
    /// keys are found only by recomputing their name (see [`KeyRef`]).
    pub(crate) const PREFIX: &'static str = "waha-api-key/";

    /// What the second name of a server's key adds to the first. A server ID
    /// has no `/`, so the name can't be another server's. Never change it
    /// either.
    const SECOND_SUFFIX: &'static str = "/2";

    /// The key reference for a new server, `waha-api-key/<server_id>`.
    ///
    /// `server_id` is the server's ID (`ServerId` once #21 lands). A [`Secret`]
    /// cannot be passed here: it has no `Display`.
    // TODO(#21): take `&waha_types::ServerId` once it exists, so the types
    // enforce R3 ("never derived from the key"). Until then any `Display`
    // value compiles here, `secret.expose()` included.
    #[must_use]
    pub fn for_server(server_id: &impl fmt::Display) -> Self {
        Self(format!("{}{server_id}", Self::PREFIX))
    }

    /// Every name a server's key can be stored under: the one of
    /// [`KeyRef::for_server`], then `waha-api-key/<server_id>/2`. Delete both
    /// to delete a server's key for sure.
    #[must_use]
    pub fn all_for_server(server_id: &impl fmt::Display) -> [Self; 2] {
        let first = Self::for_server(server_id);
        let second = Self(format!("{first}{}", Self::SECOND_SUFFIX));
        [first, second]
    }

    /// The key reference as a string, which is also the keychain account name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a secrets operation failed (spec M1-12, R7). No variant holds a secret,
/// a passphrase or a platform error message: only a [`KeyRef`] and a kind.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SecretError {
    /// The secrets file has not been unlocked with the passphrase yet, or it
    /// was created again under a passphrase this session doesn't have.
    #[error("the secrets file is locked; unlock it with the passphrase first")]
    Locked,
    /// The passphrase given to unlock the secrets file did not decrypt it:
    /// the passphrase is wrong, or the file was changed. The cipher cannot
    /// tell these two apart. Only unlocking returns it.
    #[error("wrong passphrase, or the secrets file was changed")]
    WrongPassphrase,
    /// The secrets file has an unknown format, version or KDF setting, is
    /// too large, or its decrypted contents are not valid. Also returned
    /// when the file no longer decrypts under the key the store was
    /// unlocked with: the file was changed.
    #[error("the secrets file is corrupt or has an unknown format")]
    Corrupt,
    /// No OS keychain is reachable (and no fallback applies).
    #[error("no OS keychain is available")]
    Unavailable,
    /// The OS keychain refused an operation on `key_ref`.
    #[error("keychain error for {key_ref}: {kind}")]
    Keychain {
        /// The entry the operation was for.
        key_ref: KeyRef,
        /// What went wrong.
        kind: KeychainErrorKind,
    },
    /// Reading or writing the secrets file failed.
    #[error("secrets file I/O error: {kind}")]
    Io {
        /// The I/O error kind.
        kind: std::io::ErrorKind,
    },
    /// The secret is too large to store: the secrets file would grow over
    /// 1 MiB.
    #[error("too large to store: the secrets file would grow over 1 MiB")]
    TooLarge,
    /// A cryptographic step failed: the system random number generator, the
    /// key derivation (settings Argon2 rejects), the cipher, or encoding the
    /// plaintext.
    #[error("cryptography error")]
    Crypto,
}

/// What a keychain error was about. The keychain library's details are
/// dropped because they can include the secret's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeychainErrorKind {
    /// The keychain is locked or the app has no access to it.
    AccessDenied,
    /// The platform keychain service failed.
    Platform,
    /// The stored value is not valid UTF-8.
    BadEncoding,
    /// The stored value has a format the keychain library doesn't expect.
    BadData,
    /// The keychain itself has an unexpected format.
    BadStore,
    /// The service or account name is longer than the platform allows.
    TooLong,
    /// The platform rejected a parameter.
    Invalid,
    /// More than one keychain item matches the entry.
    Ambiguous,
    /// No keychain store is configured.
    NoStore,
    /// The keychain does not support the operation.
    Unsupported,
    /// Any other keychain error.
    Other,
}

impl fmt::Display for KeychainErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::AccessDenied => "access denied",
            Self::Platform => "platform failure",
            Self::BadEncoding => "stored value is not UTF-8",
            Self::BadData => "stored value has an unexpected format",
            Self::BadStore => "keychain has an unexpected format",
            Self::TooLong => "name too long",
            Self::Invalid => "invalid parameter",
            Self::Ambiguous => "more than one matching item",
            Self::NoStore => "no keychain store",
            Self::Unsupported => "not supported",
            Self::Other => "other error",
        };
        f.write_str(text)
    }
}

/// The store [`open`] picked: the OS keychain, or the encrypted secrets file
/// (Linux without a Secret Service). Either way it is a [`SecretStore`]. Keep
/// this one handle; when [`OpenedStore::needs_unlock`] says so, call
/// [`OpenedStore::unlock`] with the user's passphrase. Both exist on every
/// platform, so callers need no `cfg`.
#[derive(Debug)]
pub struct OpenedStore {
    backend: Backend,
    ignored_secrets_file: bool,
}

#[derive(Debug)]
enum Backend {
    Keychain(KeychainStore),
    #[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
    File(FileStore),
}

impl OpenedStore {
    /// The encrypted secrets file, when [`open`] fell back to it (tests).
    #[cfg(test)]
    pub(crate) fn file_store(&self) -> Option<&FileStore> {
        match &self.backend {
            Backend::File(store) => Some(store),
            Backend::Keychain(_) => None,
        }
    }

    /// True while the store can't be used until the user's passphrase
    /// unlocks it: it is the secrets file, and it is locked. Always false for
    /// the OS keychain.
    ///
    /// For the secrets file it waits while another call on the store runs:
    /// an unlock holds the store while it waits for the lock file and for
    /// its whole Argon2 run (see [`OpenedStore::unlock`]).
    #[must_use]
    pub fn needs_unlock(&self) -> bool {
        match &self.backend {
            Backend::Keychain(_) => false,
            #[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
            Backend::File(store) => store.is_locked(),
        }
    }

    /// True when [`open`] picked the OS keychain although
    /// `<data_dir>/secrets.enc` exists: a Secret Service appeared after keys
    /// were saved in the file, or it failed once at startup and keys were
    /// saved in the file then. The keys in the file are not read, so the
    /// caller should offer to move them into the keychain, or warn the user,
    /// rather than let those servers look as if their keys were lost.
    #[must_use = "keys in an ignored secrets.enc look lost: offer to move them into the keychain, or warn the user"]
    pub fn ignored_secrets_file(&self) -> bool {
        self.ignored_secrets_file
    }

    /// Unlocks the secrets file with the user's passphrase, when [`open`]
    /// fell back to it (see `FileStore::unlock`). The OS keychain has
    /// nothing to unlock: it returns `Ok(())` and ignores the passphrase.
    ///
    /// Blocks while Argon2 runs; use `spawn_blocking` in async code. For the
    /// secrets file that is about 0.1 s with the default settings and about
    /// 1.5 s with the largest a file's header may ask for (on a recent
    /// laptop; slower machines take several times longer). All that time it
    /// holds the file's exclusive lock, so other app instances on the same
    /// file wait, and so do this store's other calls. Taking the lock has no
    /// timeout: it first waits for any call another instance is running on
    /// the file, and for that process to exit if it hangs while holding the
    /// lock. `FileStore::unlock` explains why the lock is held.
    ///
    /// # Errors
    ///
    /// Only for the secrets file, which keeps its state on any error:
    /// - [`SecretError::WrongPassphrase`]: the passphrase does not decrypt
    ///   the file, or the file was changed.
    /// - [`SecretError::Corrupt`]: the file has an unknown format, version
    ///   or KDF setting, is over 1 MiB, or its contents are not valid.
    /// - [`SecretError::Io`]: the data folder, the lock file or the secrets
    ///   file can't be read or written.
    /// - [`SecretError::Crypto`]: the random number generator, the key
    ///   derivation or the cipher failed.
    pub fn unlock(&self, passphrase: &Secret) -> Result<(), SecretError> {
        match &self.backend {
            Backend::Keychain(_) => {
                let _ = passphrase;
                Ok(())
            }
            #[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
            Backend::File(store) => store.unlock(passphrase),
        }
    }

    fn inner(&self) -> &dyn SecretStore {
        match &self.backend {
            Backend::Keychain(store) => store,
            #[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
            Backend::File(store) => store,
        }
    }
}

impl SecretStore for OpenedStore {
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        self.inner().put(key_ref, secret)
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        self.inner().get(key_ref)
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        self.inner().delete(key_ref)
    }
}

/// Whether [`open`] may fall back to the secrets file: Linux only, and only
/// with the `file-fallback` feature (spec M1-12, R6).
const FILE_FALLBACK_ALLOWED: bool = cfg!(all(target_os = "linux", feature = "file-fallback"));

/// Opens the secret store for this machine (spec M1-12, R6).
///
/// Returns the OS keychain when it is reachable. On Linux without a Secret
/// Service, returns the secrets file at `<data_dir>/secrets.enc`, locked (see
/// [`OpenedStore::needs_unlock`]).
///
/// The OS keychain is detected once per process, on the first call, and the
/// answer holds for the rest of the process, a failure included. If no
/// Secret Service was reachable then (for example, it was still starting at
/// login), later calls fall back to the secrets file too, even once one is
/// running; the user must restart the app to use the keychain.
///
/// This call blocks (it may talk to D-Bus on Linux); use `spawn_blocking` in
/// async code. It only checks whether the secrets file exists: it does not
/// read it or take its lock, so it never waits for another app instance;
/// [`OpenedStore::unlock`] does.
///
/// # Errors
///
/// [`SecretError::Unavailable`] when no OS keychain is reachable and the
/// secrets file doesn't apply: not Linux, or the `file-fallback` feature is
/// off.
pub fn open(data_dir: &Path) -> Result<OpenedStore, SecretError> {
    open_with(data_dir, KeychainStore::platform, FILE_FALLBACK_ALLOWED)
}

/// [`open`] with the platform store and the fallback rule passed in, so tests
/// can run every branch on every OS.
pub(crate) fn open_with(
    data_dir: &Path,
    platform: impl FnOnce() -> Result<KeychainStore, SecretError>,
    allow_file_fallback: bool,
) -> Result<OpenedStore, SecretError> {
    let (backend, ignored_secrets_file) = match platform() {
        Ok(store) => {
            let ignored = data_dir.join(SECRETS_FILE_NAME).is_file();
            if ignored {
                tracing::warn!(
                    file = SECRETS_FILE_NAME,
                    "using the OS keychain; keys saved earlier in secrets.enc are not read"
                );
            }
            (Backend::Keychain(store), ignored)
        }
        #[cfg(any(test, all(target_os = "linux", feature = "file-fallback")))]
        Err(_) if allow_file_fallback => {
            tracing::warn!(
                file = SECRETS_FILE_NAME,
                "no Secret Service is reachable; using the encrypted secrets file"
            );
            (Backend::File(FileStore::new(data_dir)), false)
        }
        Err(err) => {
            let _ = allow_file_fallback;
            return Err(err);
        }
    };
    Ok(OpenedStore {
        backend,
        ignored_secrets_file,
    })
}

#[cfg(test)]
mod tests {
    use std::marker::PhantomData;
    use std::sync::Arc;

    use super::test_support::{LogCapture, TestDir};
    use super::*;

    #[test]
    fn key_ref_for_server_is_prefixed_server_id() {
        let key_ref = KeyRef::for_server(&"01JD2V6Q9ZKX3Y8B5N7M4P1R0T");
        assert_eq!(key_ref.as_str(), "waha-api-key/01JD2V6Q9ZKX3Y8B5N7M4P1R0T");
        assert_eq!(
            key_ref.to_string(),
            "waha-api-key/01JD2V6Q9ZKX3Y8B5N7M4P1R0T"
        );
    }

    /// Keys are found only by these names, so they never change. The second
    /// one can't be another server's: an ID has no `/`.
    #[test]
    fn a_server_has_two_key_refs_the_first_is_for_server() {
        let id = "01JD2V6Q9ZKX3Y8B5N7M4P1R0T";
        let [first, second] = KeyRef::all_for_server(&id);
        assert_eq!(first, KeyRef::for_server(&id));
        assert_eq!(second.as_str(), "waha-api-key/01JD2V6Q9ZKX3Y8B5N7M4P1R0T/2");
    }

    #[test]
    fn secret_debug_prints_redacted_placeholder() {
        let secret = Secret::new("sk-live-1234567890".to_owned());
        let debug = format!("{secret:?}");
        assert_eq!(debug, "Secret(***)");
        assert!(!debug.contains("sk-live"), "{debug}");
        // Nested in other Debug output, too.
        let nested = format!("{:?}", Some(&secret));
        assert!(!nested.contains("sk-live"), "{nested}");
    }

    #[test]
    fn secret_expose_returns_value() {
        let secret = Secret::new("sk-live-1234567890".to_owned());
        assert_eq!(secret.expose(), "sk-live-1234567890");
    }

    // Compile-time trait probes: an inherent associated const wins over the
    // trait's default only when the bound holds, so `DISPLAY` is true exactly
    // when `T: Display`.
    trait NotDisplay {
        const DISPLAY: bool = false;
    }
    struct DisplayProbe<T: ?Sized>(PhantomData<T>);
    impl<T: ?Sized> NotDisplay for DisplayProbe<T> {}
    impl<T: ?Sized + fmt::Display> DisplayProbe<T> {
        const DISPLAY: bool = true;
    }

    trait NotSerialize {
        const SERIALIZE: bool = false;
    }
    struct SerializeProbe<T: ?Sized>(PhantomData<T>);
    impl<T: ?Sized> NotSerialize for SerializeProbe<T> {}
    impl<T: ?Sized + serde::Serialize> SerializeProbe<T> {
        const SERIALIZE: bool = true;
    }

    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn secret_implements_neither_display_nor_serialize() {
        // The probes work: String has both.
        assert!(DisplayProbe::<String>::DISPLAY);
        assert!(SerializeProbe::<String>::SERIALIZE);
        assert!(!DisplayProbe::<Secret>::DISPLAY);
        assert!(!SerializeProbe::<Secret>::SERIALIZE);
    }

    trait NotClone {
        const CLONE: bool = false;
    }
    struct CloneProbe<T: ?Sized>(PhantomData<T>);
    impl<T: ?Sized> NotClone for CloneProbe<T> {}
    impl<T: Clone> CloneProbe<T> {
        const CLONE: bool = true;
    }

    trait NotEq {
        const EQ: bool = false;
    }
    struct EqProbe<T: ?Sized>(PhantomData<T>);
    impl<T: ?Sized> NotEq for EqProbe<T> {}
    impl<T: ?Sized + Eq> EqProbe<T> {
        const EQ: bool = true;
    }

    /// Callers (#34) can forward and compare errors, and share one keychain
    /// handle. `Secret` stays neither `Clone` nor comparable (R5).
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn errors_are_clone_and_comparable_and_keychain_store_is_clone() {
        // The probes work: String has both.
        assert!(CloneProbe::<String>::CLONE);
        assert!(EqProbe::<String>::EQ);
        assert!(CloneProbe::<SecretError>::CLONE, "SecretError: Clone");
        assert!(EqProbe::<SecretError>::EQ, "SecretError: Eq");
        assert!(CloneProbe::<KeychainStore>::CLONE, "KeychainStore: Clone");
        assert!(!CloneProbe::<Secret>::CLONE, "Secret must not be Clone");
        assert!(!EqProbe::<Secret>::EQ, "Secret must not be Eq");
    }

    fn assert_store<T: SecretStore + 'static>() {}

    #[test]
    fn secret_store_is_object_safe_send_sync() {
        assert_store::<MemoryStore>();
        assert_store::<KeychainStore>();
        assert_store::<OpenedStore>();
        assert_store::<FileStore>();
        let _: fn(&dyn SecretStore) = |_| {};
        let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
        let shared = Arc::clone(&store);
        std::thread::spawn(move || shared.get(&KeyRef::for_server(&"a")).map(|s| s.is_none()))
            .join()
            .expect("the thread does not panic")
            .expect("get succeeds");
    }

    fn mock_keychain() -> KeychainStore {
        KeychainStore::with_credential_store(
            keyring_core::mock::Store::new().expect("the mock store builds"),
        )
    }

    #[test]
    fn open_falls_back_to_file_store_when_platform_store_is_unavailable() {
        let dir = TestDir::new("open-fallback");
        let opened = open_with(dir.path(), || Err(SecretError::Unavailable), true)
            .expect("falls back to the file store");
        let store = opened.file_store().expect("the file store");
        assert!(store.is_locked());
        assert_eq!(store.path(), dir.path().join("secrets.enc"));
        assert!(opened.needs_unlock());
        assert!(!opened.ignored_secrets_file());
        assert!(matches!(
            opened.get(&KeyRef::for_server(&"a")),
            Err(SecretError::Locked)
        ));
    }

    /// The caller keeps one handle: it learns the store needs the
    /// passphrase, unlocks it through the same handle, and uses it.
    #[test]
    fn opened_file_store_needs_unlock_until_unlocked() {
        let dir = TestDir::new("open-unlock");
        let passphrase = || Secret::new("the passphrase".to_owned());
        // An existing file keeps its header's (cheap) KDF settings.
        FileStore::with_kdf_params(dir.path(), file::TEST_KDF)
            .unlock(&passphrase())
            .expect("create the file");

        let opened = open_with(dir.path(), || Err(SecretError::Unavailable), true)
            .expect("falls back to the file store");
        assert!(opened.needs_unlock());
        // No cfg and no `file_store()` needed: `unlock` is on the handle.
        let err = opened
            .unlock(&Secret::new("not the passphrase".to_owned()))
            .expect_err("a wrong passphrase fails");
        assert!(matches!(err, SecretError::WrongPassphrase), "{err:?}");
        assert!(opened.needs_unlock());
        opened.unlock(&passphrase()).expect("unlock");
        assert!(!opened.needs_unlock());
        let key_ref = KeyRef::for_server(&"srv");
        opened
            .put(&key_ref, &Secret::new("value".to_owned()))
            .expect("put");
        assert_eq!(
            opened
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("value")
        );
    }

    /// The OS keychain has nothing to unlock, so the caller can call
    /// `unlock` on whatever `open` returned.
    #[test]
    fn opened_keychain_unlock_is_a_no_op() {
        let dir = TestDir::new("open-unlock-keychain");
        let opened = open_with(dir.path(), || Ok(mock_keychain()), true).expect("keychain");
        opened
            .unlock(&Secret::new("any passphrase".to_owned()))
            .expect("nothing to unlock");
        assert!(!opened.needs_unlock());
        assert!(
            !dir.path().join("secrets.enc").exists(),
            "no file is created"
        );
    }

    #[test]
    fn open_reports_unavailable_when_fallback_is_off() {
        let dir = TestDir::new("open-no-fallback");
        let result = open_with(dir.path(), || Err(SecretError::Unavailable), false);
        assert!(
            matches!(result, Err(SecretError::Unavailable)),
            "{result:?}"
        );
    }

    #[test]
    fn open_prefers_platform_store_when_reachable() {
        let dir = TestDir::new("open-keychain");
        for allow_file_fallback in [false, true] {
            let opened = open_with(dir.path(), || Ok(mock_keychain()), allow_file_fallback)
                .expect("the keychain is reachable");
            assert!(opened.file_store().is_none(), "{opened:?}");
            assert!(!opened.needs_unlock());
            assert!(!opened.ignored_secrets_file());
            let key_ref = KeyRef::for_server(&"srv");
            opened
                .put(&key_ref, &Secret::new("value".to_owned()))
                .expect("put through OpenedStore");
            assert_eq!(
                opened
                    .get(&key_ref)
                    .expect("get")
                    .as_ref()
                    .map(Secret::expose),
                Some("value")
            );
        }
    }

    /// When the keychain wins over an existing secrets file (a Secret
    /// Service that appeared later, or one that failed once at startup),
    /// the keys in the file are not read. The caller must be told, so it
    /// can offer to move them or warn the user, not just a log line.
    #[test]
    fn open_reports_an_ignored_secrets_file() {
        let dir = TestDir::new("open-ignored-file");
        let opened = open_with(dir.path(), || Ok(mock_keychain()), true).expect("keychain");
        assert!(!opened.ignored_secrets_file(), "no file, nothing ignored");

        std::fs::write(dir.path().join("secrets.enc"), b"x").expect("write a stand-in file");
        let logs = LogCapture::default();
        let opened = logs
            .run(|| open_with(dir.path(), || Ok(mock_keychain()), true))
            .expect("keychain");
        assert!(!opened.needs_unlock());
        assert!(
            opened.ignored_secrets_file(),
            "the caller learns that secrets.enc is ignored"
        );
        assert!(logs.text().contains("secrets.enc"), "{}", logs.text());

        // The fallback reads the file, so nothing is ignored then.
        {
            let opened = open_with(dir.path(), || Err(SecretError::Unavailable), true)
                .expect("falls back to the file store");
            assert!(!opened.ignored_secrets_file());
        }
    }

    /// AC6: on Linux CI there is no Secret Service, so the real detection
    /// fails and `open` returns the locked file store. Ignored by default
    /// because a Linux desktop with GNOME Keyring has a Secret Service; the
    /// Linux CI job runs it by name.
    #[cfg(all(target_os = "linux", feature = "file-fallback"))]
    #[test]
    #[ignore = "needs a Linux machine without a Secret Service (Linux CI)"]
    fn linux_without_secret_service_opens_locked_file_store() {
        let dir = TestDir::new("open-linux");
        let opened = open(dir.path()).expect("open falls back");
        let store = opened.file_store().expect("the file store");
        assert!(store.is_locked());
        assert!(opened.needs_unlock());
        assert_eq!(store.path(), dir.path().join("secrets.enc"));
    }

    const LEAKY: &str = "sk-live-LEAK-0123456789";

    /// Asserts that neither the logs nor the error's Display or Debug contain
    /// the secret (as text, or as the byte list a `Vec<u8>` Debug prints).
    fn assert_no_leak(what: &str, logs: &str, err: &SecretError) {
        let bytes = format!("{:?}", LEAKY.as_bytes());
        let bytes_inner = bytes.trim_start_matches('[').trim_end_matches(']');
        for text in [logs.to_owned(), err.to_string(), format!("{err:?}")] {
            assert!(!text.contains(LEAKY), "{what}: secret in {text}");
            assert!(
                !text.contains(bytes_inner),
                "{what}: secret bytes in {text}"
            );
        }
    }

    #[test]
    fn failing_put_logs_no_secret() {
        let key_ref = KeyRef::for_server(&"srv-log");
        let secret = Secret::new(LEAKY.to_owned());

        // Keychain: the platform error payloads carry the secret.
        let mock_store = keyring_core::mock::Store::new().expect("mock store");
        let keychain = KeychainStore::with_credential_store(mock_store.clone());
        let injected: Vec<keyring_core::Error> = vec![
            keyring_core::Error::BadEncoding(LEAKY.as_bytes().to_vec()),
            keyring_core::Error::PlatformFailure(format!("failed on {LEAKY}").into()),
            keyring_core::Error::NoStorageAccess(format!("locked {LEAKY}").into()),
        ];
        for error in injected {
            let entry = keyring_core::Entry::new_in_store(
                &(mock_store.clone() as Arc<keyring_core::CredentialStore>),
                SERVICE,
                key_ref.as_str(),
            )
            .expect("mock entry");
            entry
                .as_any()
                .downcast_ref::<keyring_core::mock::Cred>()
                .expect("a mock credential")
                .set_error(error);
            let logs = LogCapture::default();
            let err = logs
                .run(|| keychain.put(&key_ref, &secret))
                .expect_err("the injected error fails the put");
            let text = logs.text();
            assert!(
                text.contains(key_ref.as_str()),
                "logs name the key_ref: {text}"
            );
            assert!(text.contains("kind"), "logs name the kind: {text}");
            assert_no_leak("keychain put", &text, &err);
        }

        // File store: locked, then a change that fails reading the file.
        {
            let dir = TestDir::new("log-file");
            let store = FileStore::with_kdf_params(dir.path(), file::TEST_KDF);
            let logs = LogCapture::default();
            let err = logs
                .run(|| store.put(&key_ref, &secret))
                .expect_err("a locked store fails");
            assert!(matches!(err, SecretError::Locked), "{err:?}");
            let text = logs.text();
            assert!(text.contains(key_ref.as_str()), "{text}");
            assert_no_leak("locked file put", &text, &err);

            store
                .unlock(&Secret::new("passphrase".to_owned()))
                .expect("unlock");
            let path = store.path().to_path_buf();
            std::fs::remove_file(&path).expect("remove the file");
            std::fs::create_dir(&path).expect("a folder where the file was");
            let logs = LogCapture::default();
            let err = logs
                .run(|| store.put(&key_ref, &secret))
                .expect_err("reading the file fails");
            assert!(matches!(err, SecretError::Io { .. }), "{err:?}");
            let text = logs.text();
            assert!(text.contains(key_ref.as_str()), "{text}");
            assert_no_leak("failed file read", &text, &err);
        }
    }

    #[test]
    fn failing_unlock_logs_no_passphrase() {
        let dir = TestDir::new("log-unlock");
        let store = FileStore::with_kdf_params(dir.path(), file::TEST_KDF);
        store
            .unlock(&Secret::new("right passphrase".to_owned()))
            .expect("first unlock creates the file");
        let reopened = FileStore::with_kdf_params(dir.path(), file::TEST_KDF);
        let logs = LogCapture::default();
        let err = logs
            .run(|| reopened.unlock(&Secret::new(LEAKY.to_owned())))
            .expect_err("a wrong passphrase fails");
        assert!(matches!(err, SecretError::WrongPassphrase), "{err:?}");
        assert!(!logs.text().is_empty(), "the failure is logged");
        assert_no_leak("failed unlock", &logs.text(), &err);
    }

    #[test]
    fn store_debug_output_hides_secrets() {
        let key_ref = KeyRef::for_server(&"srv-debug");
        let secret = Secret::new(LEAKY.to_owned());

        let memory = MemoryStore::default();
        memory.put(&key_ref, &secret).expect("memory put");
        assert_eq!(format!("{memory:?}"), "MemoryStore { entries: 1 }");

        let keychain = mock_keychain();
        keychain.put(&key_ref, &secret).expect("keychain put");
        let debug = format!("{keychain:?}");
        assert!(debug.starts_with("KeychainStore {"), "{debug}");
        assert!(!debug.contains(LEAKY), "{debug}");
        let dir = TestDir::new("debug-opened");
        let opened = open_with(dir.path(), || Ok(keychain), false).expect("keychain");
        assert!(!format!("{opened:?}").contains(LEAKY));

        {
            let dir = TestDir::new("debug-file");
            let store = FileStore::with_kdf_params(dir.path(), file::TEST_KDF);
            store
                .unlock(&Secret::new("passphrase".to_owned()))
                .expect("unlock");
            store.put(&key_ref, &secret).expect("file put");
            assert_eq!(
                format!("{store:?}"),
                format!("FileStore {{ path: {:?}, locked: false }}", store.path())
            );
        }
    }
}
