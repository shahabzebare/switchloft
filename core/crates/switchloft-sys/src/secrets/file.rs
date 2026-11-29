//! The encrypted secrets file, used on Linux when no Secret Service is
//! reachable (spec M1-12, R6). Feature `file-fallback`.
//!
//! File format, version 1 (all integers little-endian):
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | 0 | 8 | magic `SLSECRET` |
//! | 8 | 1 | format version, `1` |
//! | 9 | 1 | KDF id, `1` = Argon2id v0x13 |
//! | 10 | 4 | Argon2 memory cost in KiB |
//! | 14 | 4 | Argon2 time cost (passes) |
//! | 18 | 4 | Argon2 parallelism (lanes) |
//! | 22 | 16 | random salt |
//! | 38 | 24 | random XChaCha20-Poly1305 nonce |
//! | 62 | n + 16 | ciphertext and tag of a JSON map from key ref to secret |
//!
//! The whole 62-byte header is the AEAD associated data, so changing any
//! header byte makes decryption fail. KDF settings outside sane bounds are
//! rejected before any key derivation, so a changed header can't make the
//! app allocate huge amounts of memory.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use zeroize::Zeroizing;

use super::{KeyRef, SECRETS_FILE_NAME, Secret, SecretError, SecretStore};

pub(crate) const MAGIC: &[u8; 8] = b"SLSECRET";
pub(crate) const FORMAT_VERSION: u8 = 1;
/// KDF id 1: Argon2id, version 0x13.
pub(crate) const KDF_ARGON2ID_V13: u8 = 1;
pub(crate) const SALT_LEN: usize = 16;
pub(crate) const NONCE_LEN: usize = 24;
pub(crate) const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;

pub(crate) const OFFSET_VERSION: usize = 8;
pub(crate) const OFFSET_KDF: usize = 9;
pub(crate) const OFFSET_M_COST: usize = 10;
pub(crate) const OFFSET_T_COST: usize = 14;
pub(crate) const OFFSET_P_COST: usize = 18;
pub(crate) const OFFSET_SALT: usize = 22;
pub(crate) const OFFSET_NONCE: usize = OFFSET_SALT + SALT_LEN;
pub(crate) const HEADER_LEN: usize = OFFSET_NONCE + NONCE_LEN;

/// Argon2id settings, stored in the file header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KdfParams {
    /// Memory cost in KiB.
    pub(crate) m_cost_kib: u32,
    /// Number of passes.
    pub(crate) t_cost: u32,
    /// Number of lanes.
    pub(crate) p_cost: u32,
}

impl KdfParams {
    /// The second recommended setting of RFC 9106 §4: 64 MiB, 3 passes,
    /// 4 lanes.
    pub(crate) const DEFAULT: Self = Self {
        m_cost_kib: 64 * 1024,
        t_cost: 3,
        p_cost: 4,
    };
    /// Upper bounds for settings read from a file: 256 MiB, 16 passes,
    /// 16 lanes.
    pub(crate) const MAX_M_COST_KIB: u32 = 256 * 1024;
    pub(crate) const MAX_T_COST: u32 = 16;
    pub(crate) const MAX_P_COST: u32 = 16;

    /// Whether the settings are inside the bounds a file may ask for.
    pub(crate) fn is_within_bounds(&self) -> bool {
        (1..=Self::MAX_P_COST).contains(&self.p_cost)
            && (1..=Self::MAX_T_COST).contains(&self.t_cost)
            && (8 * self.p_cost..=Self::MAX_M_COST_KIB).contains(&self.m_cost_kib)
    }
}

/// Tiny KDF settings so tests run fast. Never used outside tests.
#[cfg(test)]
pub(crate) const TEST_KDF: KdfParams = KdfParams {
    m_cost_kib: 8,
    t_cost: 1,
    p_cost: 1,
};

type Entries = BTreeMap<String, Zeroizing<String>>;

enum State {
    Locked,
    Unlocked(Unlocked),
}

struct Unlocked {
    /// The derived key, kept for the app session instead of the passphrase.
    key: Zeroizing<[u8; KEY_LEN]>,
    salt: [u8; SALT_LEN],
    kdf: KdfParams,
    entries: Entries,
}

/// All secrets in one encrypted file, `<data dir>/secrets.enc`, under a key
/// derived from the user's passphrase with Argon2id (spec M1-12, R6).
///
/// It starts locked: every call returns [`SecretError::Locked`] until
/// [`FileStore::unlock`] succeeds. The passphrase is never stored; the derived
/// key stays in memory for the app session and is wiped on drop. Unlocking
/// and every write run Argon2 or file I/O and block.
pub struct FileStore {
    path: PathBuf,
    kdf: KdfParams,
    state: Mutex<State>,
}

impl FileStore {
    /// A locked store for `<data_dir>/secrets.enc`. Does no I/O.
    pub fn new(data_dir: &Path) -> Self {
        Self::with_kdf_params(data_dir, KdfParams::DEFAULT)
    }

    /// A locked store that creates new files with `kdf` (tests use cheap
    /// settings). Existing files keep the settings in their header.
    pub(crate) fn with_kdf_params(data_dir: &Path, kdf: KdfParams) -> Self {
        Self {
            path: data_dir.join(SECRETS_FILE_NAME),
            kdf,
            state: Mutex::new(State::Locked),
        }
    }

    /// The secrets file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// True until [`FileStore::unlock`] succeeds.
    pub fn is_locked(&self) -> bool {
        matches!(*self.state(), State::Locked)
    }

    /// Unlocks the store with the user's passphrase.
    ///
    /// If the file exists, the passphrase must decrypt it; otherwise this
    /// fails with [`SecretError::WrongPassphrase`] (or
    /// [`SecretError::Corrupt`]) and the store keeps its current state. If
    /// the file does not exist, it is created, empty, under this passphrase
    /// (with the data folder, if needed).
    pub fn unlock(&self, passphrase: &Secret) -> Result<(), SecretError> {
        // Held for the whole unlock so a concurrent put can't write between
        // reading and replacing the state.
        let mut state = self.state();
        match self.load_or_create(passphrase.expose().as_bytes()) {
            Ok(unlocked) => {
                *state = State::Unlocked(unlocked);
                Ok(())
            }
            Err(err) => {
                // Never log the passphrase; the error holds only a kind.
                tracing::warn!(error = %err, "could not unlock the secrets file");
                Err(err)
            }
        }
    }

    /// Opens the existing file, or creates an empty one.
    fn load_or_create(&self, passphrase: &[u8]) -> Result<Unlocked, SecretError> {
        match fs::read(&self.path) {
            Ok(bytes) => open_file(&bytes, passphrase),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                if let Some(parent) = self.path.parent() {
                    fs::create_dir_all(parent).map_err(io_error)?;
                }
                let mut salt = [0u8; SALT_LEN];
                fill_random(&mut salt)?;
                let unlocked = Unlocked {
                    key: derive_key(passphrase, &salt, self.kdf)?,
                    salt,
                    kdf: self.kdf,
                    entries: Entries::new(),
                };
                self.write(&unlocked, &unlocked.entries)?;
                Ok(unlocked)
            }
            Err(err) => Err(io_error(err)),
        }
    }

    /// Encrypts `entries` and replaces the file atomically.
    fn write(&self, unlocked: &Unlocked, entries: &Entries) -> Result<(), SecretError> {
        let bytes = seal(&unlocked.key, &unlocked.salt, unlocked.kdf, entries)?;
        write_atomic(&self.path, &bytes)
    }

    /// Applies `change` to a copy of the entries, writes the copy, and keeps
    /// it only if the write succeeded, so memory always matches the file.
    /// `change` returns false when nothing changed (no write needed).
    fn update(
        &self,
        key_ref: &KeyRef,
        op: &'static str,
        change: impl FnOnce(&mut Entries) -> bool,
    ) -> Result<(), SecretError> {
        let mut state = self.state();
        let result = match &mut *state {
            State::Locked => Err(SecretError::Locked),
            State::Unlocked(unlocked) => {
                let mut entries = unlocked.entries.clone();
                if change(&mut entries) {
                    self.write(unlocked, &entries)
                        .map(|()| unlocked.entries = entries)
                } else {
                    Ok(())
                }
            }
        };
        if let Err(err) = &result {
            log_failure(key_ref, op, err);
        }
        result
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every state change is a single assignment after all fallible work,
        // so a poisoned lock still holds a consistent state.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for FileStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileStore")
            .field("path", &self.path)
            .field("locked", &self.is_locked())
            .finish()
    }
}

impl SecretStore for FileStore {
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        self.update(key_ref, "put", |entries| {
            entries.insert(
                key_ref.as_str().to_owned(),
                Zeroizing::new(secret.expose().to_owned()),
            );
            true
        })
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        match &*self.state() {
            State::Locked => {
                let err = SecretError::Locked;
                log_failure(key_ref, "get", &err);
                Err(err)
            }
            State::Unlocked(unlocked) => Ok(unlocked
                .entries
                .get(key_ref.as_str())
                .map(|value| Secret::new(value.as_str().to_owned()))),
        }
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        self.update(key_ref, "delete", |entries| {
            entries.remove(key_ref.as_str()).is_some()
        })
    }
}

/// Logs a failed operation with the key reference and the error kind only.
fn log_failure(key_ref: &KeyRef, op: &'static str, err: &SecretError) {
    tracing::warn!(key_ref = %key_ref, kind = %err, op, "secrets file operation failed");
}

fn io_error(err: io::Error) -> SecretError {
    SecretError::Io { kind: err.kind() }
}

fn fill_random(buf: &mut [u8]) -> Result<(), SecretError> {
    getrandom::fill(buf).map_err(|_| SecretError::Crypto)
}

/// Derives the file key from the passphrase with Argon2id v0x13.
fn derive_key(
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, SecretError> {
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(KEY_LEN))
        .map_err(|_| SecretError::Corrupt)?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase, salt, &mut key[..])
        .map_err(|_| SecretError::Crypto)?;
    Ok(key)
}

fn cipher(key: &[u8; KEY_LEN]) -> Result<XChaCha20Poly1305, SecretError> {
    XChaCha20Poly1305::new_from_slice(key).map_err(|_| SecretError::Crypto)
}

fn encode_header(kdf: KdfParams, salt: &[u8; SALT_LEN], nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.push(FORMAT_VERSION);
    header.push(KDF_ARGON2ID_V13);
    header.extend_from_slice(&kdf.m_cost_kib.to_le_bytes());
    header.extend_from_slice(&kdf.t_cost.to_le_bytes());
    header.extend_from_slice(&kdf.p_cost.to_le_bytes());
    header.extend_from_slice(salt);
    header.extend_from_slice(nonce);
    header
}

/// The header fields, read and checked.
struct Header {
    kdf: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
}

fn parse_header(bytes: &[u8]) -> Result<Header, SecretError> {
    if bytes.len() < HEADER_LEN + TAG_LEN
        || &bytes[..MAGIC.len()] != MAGIC
        || bytes[OFFSET_VERSION] != FORMAT_VERSION
        || bytes[OFFSET_KDF] != KDF_ARGON2ID_V13
    {
        return Err(SecretError::Corrupt);
    }
    let u32_at = |at: usize| {
        let mut le = [0u8; 4];
        le.copy_from_slice(&bytes[at..at + 4]);
        u32::from_le_bytes(le)
    };
    let kdf = KdfParams {
        m_cost_kib: u32_at(OFFSET_M_COST),
        t_cost: u32_at(OFFSET_T_COST),
        p_cost: u32_at(OFFSET_P_COST),
    };
    // Checked before any derivation: a changed header must not make Argon2
    // allocate gigabytes or run for minutes.
    if !kdf.is_within_bounds() {
        return Err(SecretError::Corrupt);
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&bytes[OFFSET_SALT..OFFSET_NONCE]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&bytes[OFFSET_NONCE..HEADER_LEN]);
    Ok(Header { kdf, salt, nonce })
}

/// Encrypts `entries` into the full file bytes (header and ciphertext), under
/// a fresh random nonce. The header is the associated data.
fn seal(
    key: &[u8; KEY_LEN],
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
    entries: &Entries,
) -> Result<Vec<u8>, SecretError> {
    let plaintext = encode_entries(entries)?;
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut nonce)?;
    let mut bytes = encode_header(kdf, salt, &nonce);
    let ciphertext = cipher(key)?
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: &plaintext,
                aad: &bytes,
            },
        )
        .map_err(|_| SecretError::Crypto)?;
    bytes.extend_from_slice(&ciphertext);
    Ok(bytes)
}

/// Parses, checks and decrypts the file bytes.
fn open_file(bytes: &[u8], passphrase: &[u8]) -> Result<Unlocked, SecretError> {
    let header = parse_header(bytes)?;
    let key = derive_key(passphrase, &header.salt, header.kdf)?;
    let plaintext = Zeroizing::new(
        cipher(&key)?
            .decrypt(
                (&header.nonce).into(),
                Payload {
                    msg: &bytes[HEADER_LEN..],
                    aad: &bytes[..HEADER_LEN],
                },
            )
            .map_err(|_| SecretError::WrongPassphrase)?,
    );
    Ok(Unlocked {
        key,
        salt: header.salt,
        kdf: header.kdf,
        entries: decode_entries(&plaintext)?,
    })
}

/// The plaintext: a JSON object from key reference to secret. It is written
/// into a buffer sized up front and wiped on drop, to limit copies.
fn encode_entries(entries: &Entries) -> Result<Zeroizing<Vec<u8>>, SecretError> {
    let view: BTreeMap<&str, &str> = entries
        .iter()
        .map(|(key_ref, secret)| (key_ref.as_str(), secret.as_str()))
        .collect();
    let estimate = 2 + entries
        .iter()
        .map(|(key_ref, secret)| 2 * (key_ref.len() + secret.len()) + 8)
        .sum::<usize>();
    let mut out = Zeroizing::new(Vec::with_capacity(estimate));
    // Serializing a map of strings can't fail.
    serde_json::to_writer(&mut *out, &view).map_err(|_| SecretError::Corrupt)?;
    Ok(out)
}

fn decode_entries(plaintext: &[u8]) -> Result<Entries, SecretError> {
    // The parse error is dropped: its message can quote the plaintext.
    let map: BTreeMap<String, String> =
        serde_json::from_slice(plaintext).map_err(|_| SecretError::Corrupt)?;
    Ok(map
        .into_iter()
        .map(|(key_ref, secret)| (key_ref, Zeroizing::new(secret)))
        .collect())
}

/// Writes `bytes` to a temp file next to `path` (owner-only on Unix), syncs
/// it, then renames it over `path`. On failure the temp file is removed and
/// `path` is unchanged.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), SecretError> {
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(".tmp");
    let temp = PathBuf::from(temp_name);
    let result = (|| -> io::Result<()> {
        // A leftover from a crash could have other permissions.
        match fs::remove_file(&temp) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    result.map_err(|err| {
        let _ = fs::remove_file(&temp);
        io_error(err)
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{TestDir, contains_bytes, read_all_files};
    use super::*;

    const PASSPHRASE: &str = "correct horse battery staple";

    fn pass(value: &str) -> Secret {
        Secret::new(value.to_owned())
    }

    fn unlocked_store(dir: &TestDir) -> FileStore {
        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        store.unlock(&pass(PASSPHRASE)).expect("unlock");
        store
    }

    fn header(dir: &TestDir) -> Vec<u8> {
        let bytes = std::fs::read(dir.path().join("secrets.enc")).expect("the file exists");
        bytes[..HEADER_LEN].to_vec()
    }

    #[test]
    fn file_store_is_locked_until_unlock() {
        let dir = TestDir::new("file-locked");
        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        let key_ref = KeyRef::for_server(&"srv");
        assert!(store.is_locked());
        assert!(matches!(
            store.put(&key_ref, &pass("v")),
            Err(SecretError::Locked)
        ));
        assert!(matches!(store.get(&key_ref), Err(SecretError::Locked)));
        assert!(matches!(store.delete(&key_ref), Err(SecretError::Locked)));
        assert!(!store.path().exists(), "a locked store writes nothing");

        store.unlock(&pass(PASSPHRASE)).expect("unlock");
        assert!(!store.is_locked());
        store.put(&key_ref, &pass("v")).expect("put after unlock");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("v")
        );
    }

    #[test]
    fn unlock_creates_file_with_versioned_header() {
        let dir = TestDir::new("file-header");
        let _store = unlocked_store(&dir);
        let bytes = std::fs::read(dir.path().join("secrets.enc")).expect("the file exists");
        assert_eq!(&bytes[..8], b"SLSECRET");
        assert_eq!(bytes[OFFSET_VERSION], 1, "format version");
        assert_eq!(bytes[OFFSET_KDF], 1, "Argon2id v0x13");
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
        assert_eq!(u32_at(OFFSET_M_COST), TEST_KDF.m_cost_kib);
        assert_eq!(u32_at(OFFSET_T_COST), TEST_KDF.t_cost);
        assert_eq!(u32_at(OFFSET_P_COST), TEST_KDF.p_cost);
        assert_eq!(HEADER_LEN, 62);
        assert_ne!(&bytes[OFFSET_SALT..OFFSET_NONCE], &[0u8; SALT_LEN][..]);
        assert_ne!(&bytes[OFFSET_NONCE..HEADER_LEN], &[0u8; NONCE_LEN][..]);
        // An empty map, `{}`, plus the tag.
        assert_eq!(bytes.len(), HEADER_LEN + 2 + TAG_LEN);
    }

    #[test]
    fn unlock_creates_missing_data_dir() {
        let dir = TestDir::new("file-mkdir");
        let data_dir = dir.path().join("not").join("there");
        let store = FileStore::with_kdf_params(&data_dir, TEST_KDF);
        store
            .unlock(&pass(PASSPHRASE))
            .expect("unlock creates the folder");
        assert!(data_dir.join("secrets.enc").is_file());
    }

    #[test]
    fn file_plaintext_is_json_map_of_key_ref_to_secret() {
        let dir = TestDir::new("file-json");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv-json");
        store.put(&key_ref, &pass("the-secret")).expect("put");
        let bytes = std::fs::read(store.path()).expect("read");
        let opened = open_file(&bytes, PASSPHRASE.as_bytes()).expect("decrypts");
        let entries: Vec<(&str, &str)> = opened
            .entries
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(entries, [("waha-api-key/srv-json", "the-secret")]);
    }

    #[test]
    fn wrong_passphrase_fails_and_stays_locked() {
        let dir = TestDir::new("file-wrong");
        let key_ref = KeyRef::for_server(&"srv");
        unlocked_store(&dir)
            .put(&key_ref, &pass("kept"))
            .expect("put");

        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        let err = store
            .unlock(&pass("not the passphrase"))
            .expect_err("a wrong passphrase fails");
        assert!(matches!(err, SecretError::WrongPassphrase), "{err:?}");
        assert!(store.is_locked());
        assert!(matches!(store.get(&key_ref), Err(SecretError::Locked)));

        store
            .unlock(&pass(PASSPHRASE))
            .expect("the right passphrase");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("kept")
        );
    }

    #[test]
    fn failed_reunlock_keeps_store_unlocked() {
        let dir = TestDir::new("file-reunlock");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        store.put(&key_ref, &pass("kept")).expect("put");
        let err = store
            .unlock(&pass("not the passphrase"))
            .expect_err("a wrong passphrase fails");
        assert!(matches!(err, SecretError::WrongPassphrase), "{err:?}");
        assert!(!store.is_locked(), "the current key stays in place");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("kept")
        );
        store
            .put(&key_ref, &pass("new"))
            .expect("writes still work");
        store
            .unlock(&pass(PASSPHRASE))
            .expect("the right passphrase again");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("new")
        );
    }

    #[test]
    fn tampered_file_fails_to_unlock() {
        let dir = TestDir::new("file-tamper");
        let key_ref = KeyRef::for_server(&"srv");
        unlocked_store(&dir)
            .put(&key_ref, &pass("the-secret"))
            .expect("put");
        let path = dir.path().join("secrets.enc");
        let good = std::fs::read(&path).expect("read");
        let len = good.len();

        let flip = |at: usize| {
            let mut bytes = good.clone();
            bytes[at] ^= 0x01;
            bytes
        };
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("magic", flip(0)),
            ("version 2", {
                let mut bytes = good.clone();
                bytes[OFFSET_VERSION] = 2;
                bytes
            }),
            ("kdf id", flip(OFFSET_KDF)),
            ("m cost", flip(OFFSET_M_COST)),
            ("t cost", flip(OFFSET_T_COST + 1)),
            ("p cost", flip(OFFSET_P_COST + 1)),
            ("salt", flip(OFFSET_SALT)),
            ("nonce", flip(OFFSET_NONCE + 5)),
            ("ciphertext", flip(HEADER_LEN)),
            ("tag", flip(len - 1)),
            ("truncated header", good[..HEADER_LEN - 1].to_vec()),
            ("truncated tag", good[..len - 1].to_vec()),
            ("empty", Vec::new()),
            ("extra byte", {
                let mut bytes = good.clone();
                bytes.push(0);
                bytes
            }),
        ];
        for (name, bytes) in cases {
            std::fs::write(&path, &bytes).expect("write the tampered file");
            let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
            let Err(err) = store.unlock(&pass(PASSPHRASE)) else {
                panic!("{name}: a tampered file must not unlock");
            };
            assert!(
                matches!(err, SecretError::WrongPassphrase | SecretError::Corrupt),
                "{name}: {err:?}"
            );
            assert!(store.is_locked(), "{name}");
            assert!(matches!(store.get(&key_ref), Err(SecretError::Locked)));
        }

        // Format checks give Corrupt; a changed ciphertext fails the tag.
        for (name, bytes, corrupt) in [
            ("magic", flip(0), true),
            ("version", flip(OFFSET_VERSION), true),
            ("short", good[..10].to_vec(), true),
            ("ciphertext", flip(HEADER_LEN), false),
        ] {
            let result = open_file(&bytes, PASSPHRASE.as_bytes()).map(|_| ());
            if corrupt {
                assert!(matches!(result, Err(SecretError::Corrupt)), "{name}");
            } else {
                assert!(
                    matches!(result, Err(SecretError::WrongPassphrase)),
                    "{name}"
                );
            }
        }

        std::fs::write(&path, &good).expect("restore");
        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        store
            .unlock(&pass(PASSPHRASE))
            .expect("the original unlocks");
    }

    #[test]
    fn oversized_kdf_params_are_rejected_before_derivation() {
        assert!(KdfParams::DEFAULT.is_within_bounds());
        assert!(TEST_KDF.is_within_bounds());
        let base = TEST_KDF;
        for (name, params) in [
            (
                "m over 256 MiB",
                KdfParams {
                    m_cost_kib: 256 * 1024 + 1,
                    ..base
                },
            ),
            (
                "m = u32::MAX",
                KdfParams {
                    m_cost_kib: u32::MAX,
                    ..base
                },
            ),
            (
                "m under 8 per lane",
                KdfParams {
                    m_cost_kib: 15,
                    p_cost: 2,
                    ..base
                },
            ),
            ("t = 0", KdfParams { t_cost: 0, ..base }),
            ("t over 16", KdfParams { t_cost: 17, ..base }),
            ("p = 0", KdfParams { p_cost: 0, ..base }),
            (
                "p over 16",
                KdfParams {
                    m_cost_kib: 1024,
                    p_cost: 17,
                    ..base
                },
            ),
        ] {
            assert!(!params.is_within_bounds(), "{name}");
        }

        // A file that would decrypt if the settings were accepted: t = 17 is
        // cheap to derive, so only the bounds check can reject it.
        let dir = TestDir::new("file-kdf-bounds");
        let kdf = KdfParams {
            t_cost: 17,
            ..TEST_KDF
        };
        let salt = [7u8; SALT_LEN];
        let key = derive_key(PASSPHRASE.as_bytes(), &salt, kdf).expect("derive");
        let bytes = seal(&key, &salt, kdf, &Entries::new()).expect("seal");
        std::fs::write(dir.path().join("secrets.enc"), bytes).expect("write");
        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        let err = store
            .unlock(&pass(PASSPHRASE))
            .expect_err("out-of-bounds settings are rejected");
        assert!(matches!(err, SecretError::Corrupt), "{err:?}");
        assert!(store.is_locked());
    }

    #[test]
    fn file_never_contains_secret_in_plain_text() {
        let dir = TestDir::new("file-plain");
        let store = unlocked_store(&dir);
        let first = KeyRef::for_server(&"srv-1");
        let second = KeyRef::for_server(&"srv-2");
        let secrets = [
            "SECRET-ONE-abcdef",
            "SECRET-TWO-ghijkl",
            "SECRET-THREE-mnop",
        ];
        let check = |step: &str| {
            let files = read_all_files(dir.path());
            let names: Vec<_> = files
                .iter()
                .map(|(path, _)| path.file_name().map(|n| n.to_owned()))
                .collect();
            assert_eq!(
                names,
                [Some("secrets.enc".into())],
                "{step}: no temp files left"
            );
            for (path, bytes) in &files {
                for needle in secrets.iter().chain([&PASSPHRASE]) {
                    assert!(
                        !contains_bytes(bytes, needle.as_bytes()),
                        "{step}: {} contains {needle}",
                        path.display()
                    );
                }
            }
        };
        check("after unlock");
        store.put(&first, &pass(secrets[0])).expect("put");
        check("after put");
        store.put(&first, &pass(secrets[1])).expect("overwrite");
        check("after overwrite");
        store.put(&second, &pass(secrets[2])).expect("put second");
        check("after second put");
        store.delete(&second).expect("delete");
        check("after delete");
    }

    #[test]
    fn secrets_survive_reopen_with_same_passphrase() {
        let dir = TestDir::new("file-reopen");
        let key_ref = KeyRef::for_server(&"srv");
        let other = KeyRef::for_server(&"srv-other");
        {
            let store = unlocked_store(&dir);
            store.put(&key_ref, &pass("kept")).expect("put");
            store.put(&other, &pass("gone")).expect("put");
            store.delete(&other).expect("delete");
        }
        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        store.unlock(&pass(PASSPHRASE)).expect("unlock");
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("kept")
        );
        assert!(store.get(&other).expect("get").is_none());
    }

    #[test]
    fn each_write_uses_fresh_nonce_and_keeps_salt() {
        let dir = TestDir::new("file-nonce");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        let mut headers = vec![header(&dir)];
        for value in ["a", "b", "b"] {
            store.put(&key_ref, &pass(value)).expect("put");
            headers.push(header(&dir));
        }
        let salt = &headers[0][OFFSET_SALT..OFFSET_NONCE];
        for (i, h) in headers.iter().enumerate() {
            assert_eq!(
                &h[OFFSET_SALT..OFFSET_NONCE],
                salt,
                "write {i} keeps the salt"
            );
            for (j, other) in headers.iter().enumerate().skip(i + 1) {
                assert_ne!(
                    &h[OFFSET_NONCE..HEADER_LEN],
                    &other[OFFSET_NONCE..HEADER_LEN],
                    "writes {i} and {j} share a nonce"
                );
            }
        }
    }

    #[test]
    fn new_files_get_different_salts() {
        let one = TestDir::new("file-salt-1");
        let two = TestDir::new("file-salt-2");
        let _a = unlocked_store(&one);
        let _b = unlocked_store(&two);
        assert_ne!(
            &header(&one)[OFFSET_SALT..OFFSET_NONCE],
            &header(&two)[OFFSET_SALT..OFFSET_NONCE]
        );
    }

    #[test]
    fn failed_write_keeps_memory_unchanged() {
        let dir = TestDir::new("file-failed-write");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        let other = KeyRef::for_server(&"srv-other");
        store.put(&key_ref, &pass("old")).expect("put");

        // A folder where the file was makes the final rename fail.
        std::fs::remove_file(store.path()).expect("remove the file");
        std::fs::create_dir(store.path()).expect("a folder in its place");

        let err = store
            .put(&key_ref, &pass("new"))
            .expect_err("the write fails");
        assert!(matches!(err, SecretError::Io { .. }), "{err:?}");
        assert!(store.put(&other, &pass("x")).is_err());
        assert!(store.delete(&key_ref).is_err());
        assert_eq!(
            store
                .get(&key_ref)
                .expect("get")
                .as_ref()
                .map(Secret::expose),
            Some("old"),
            "memory keeps the last saved state"
        );
        assert!(store.get(&other).expect("get").is_none());
        assert!(
            !dir.path().join("secrets.enc.tmp").exists(),
            "the temp file is removed"
        );
    }

    #[test]
    fn default_kdf_params_are_argon2id_rfc9106() {
        assert_eq!(
            KdfParams::DEFAULT,
            KdfParams {
                m_cost_kib: 65_536,
                t_cost: 3,
                p_cost: 4
            }
        );
        assert_eq!(KDF_ARGON2ID_V13, 1);
        assert_eq!(FORMAT_VERSION, 1);
        assert_eq!(MAGIC, b"SLSECRET");
        let dir = TestDir::new("file-default");
        assert_eq!(FileStore::new(dir.path()).kdf, KdfParams::DEFAULT);
    }

    #[cfg(unix)]
    #[test]
    fn secrets_file_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("file-mode");
        let store = unlocked_store(&dir);
        store
            .put(&KeyRef::for_server(&"srv"), &pass("v"))
            .expect("put");
        let mode = std::fs::metadata(store.path())
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "mode {mode:o}");
    }
}
