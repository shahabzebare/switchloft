//! The encrypted secrets file, used on Linux when no Secret Service is
//! reachable (spec M1-12, R6). Feature `file-fallback`; it is built on Linux
//! only, and on every OS for tests.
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
//! app allocate huge amounts of memory. A file over 1 MiB is rejected before
//! it is read in full, and no write makes the file bigger than that.
//!
//! Several stores can share one file: two app instances, or two `open`
//! calls. Every read holds a shared lock, and every change an exclusive
//! lock, on `secrets.enc.lock` next to the file. A change first reloads the
//! file if another store wrote it, so no write is lost. Each write goes to
//! its own temp file, `secrets.enc.<random>.tmp`, which is synced and then
//! renamed over the file.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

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

/// The largest secrets file read or written: 1 MiB, room for thousands of
/// keys. A bigger file is not one this app wrote.
const MAX_FILE_LEN: usize = 1024 * 1024;

/// The largest plaintext a file of [`MAX_FILE_LEN`] bytes can hold.
const MAX_PLAINTEXT_LEN: usize = MAX_FILE_LEN - HEADER_LEN - TAG_LEN;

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

/// The key derived from the passphrase. It lives on the heap, allocated once
/// and filled in place, so moving it copies only the pointer and leaves no
/// copy of the key on the stack; it is wiped when dropped. (zeroize has no
/// `Zeroize` for `Box<[u8; N]>`, so the `Zeroizing` sits inside the box.)
type FileKey = Box<Zeroizing<[u8; KEY_LEN]>>;

enum State {
    Locked,
    Unlocked(Unlocked),
}

struct Unlocked {
    /// The derived key, kept for the app session instead of the passphrase.
    key: FileKey,
    salt: [u8; SALT_LEN],
    kdf: KdfParams,
    /// The nonce of the file version `entries` matches. Every write uses a
    /// fresh nonce, so a different one on disk means another store wrote.
    nonce: [u8; NONCE_LEN],
    entries: Entries,
}

/// How [`FileStore::lock`] locks the lock file.
#[derive(Clone, Copy)]
enum LockMode {
    /// To read the secrets file; other readers may hold it too.
    Shared,
    /// To create or replace the secrets file.
    Exclusive,
}

/// All secrets in one encrypted file, `<data dir>/secrets.enc`, under a key
/// derived from the user's passphrase with Argon2id (spec M1-12, R6).
///
/// It starts locked: every call returns [`SecretError::Locked`] until
/// [`FileStore::unlock`] succeeds. The passphrase is never stored; the derived
/// key stays in memory for the app session and is wiped on drop. Unlocking
/// and every call run Argon2 or file I/O and block.
///
/// The file is the source of truth: several stores (two app instances, or
/// two `open` calls) can share it, and each sees the others' writes. If the
/// file is created again under a new salt, the session key can't read it,
/// so the store locks itself and the user must unlock it again.
pub struct FileStore {
    path: PathBuf,
    lock_path: PathBuf,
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
        let path = data_dir.join(SECRETS_FILE_NAME);
        Self {
            lock_path: with_suffix(&path, ".lock"),
            path,
            kdf,
            state: Mutex::new(State::Locked),
        }
    }

    /// The secrets file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// True until [`FileStore::unlock`] succeeds, and again if the file is
    /// replaced by one the session key can't read.
    ///
    /// Waits while another call on this store runs: an unlock holds the
    /// store while it waits for the lock file and for its whole Argon2 run
    /// (see [`FileStore::unlock`] for how long that can be).
    #[must_use]
    pub fn is_locked(&self) -> bool {
        matches!(*self.state(), State::Locked)
    }

    /// Unlocks the store with the user's passphrase.
    ///
    /// If the file exists, the passphrase must decrypt it. If it does not
    /// exist, it is created, empty, under this passphrase (with the data
    /// folder, if needed).
    ///
    /// Any passphrase is accepted, even an empty one. The prompt that asks
    /// for it (no task owns it yet; spec M1-12, open questions) must ask for
    /// a strong one when the file is new.
    ///
    /// # Blocking
    ///
    /// Call it from `spawn_blocking` in async code. Argon2 runs with the
    /// settings in the file's header: about 0.1 s with the defaults (64 MiB,
    /// 3 passes) and about 1.5 s with the largest settings a header may ask
    /// for (256 MiB, 16 passes), measured on a recent laptop; slower
    /// machines take several times longer.
    ///
    /// For all of that time it holds the exclusive lock on
    /// `secrets.enc.lock`, from reading the file to the end. That makes
    /// "read the file, or create it if it is missing" one step, so two stores
    /// that unlock at once can't both create the file under different salts,
    /// with the second file replacing the first and any key saved in it.
    /// An existing file shares that step, so its Argon2 run is inside the
    /// lock too. Meanwhile:
    /// - every call on another store on the same file (another app instance)
    ///   waits for the lock;
    /// - every other call on this store, [`FileStore::is_locked`] included,
    ///   waits for this one.
    ///
    /// Taking the lock has no timeout. If other stores hold it, this call
    /// first waits for their calls on the file to finish: a read or write of
    /// the file each, or an Argon2 run for another unlock. If a process
    /// holding the lock hangs, this call waits until that process exits and
    /// the OS releases its lock.
    ///
    /// # Errors
    ///
    /// On any error the store keeps its current state: still locked, or
    /// still unlocked with the earlier key.
    /// - [`SecretError::WrongPassphrase`]: the passphrase does not decrypt
    ///   the file, or the file was changed.
    /// - [`SecretError::Corrupt`]: the file has an unknown format, version
    ///   or KDF setting, is over 1 MiB, or its contents are not valid.
    /// - [`SecretError::Io`]: the data folder, the lock file or the secrets
    ///   file can't be read or written.
    /// - [`SecretError::Crypto`]: the random number generator, the key
    ///   derivation or the cipher failed.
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
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        // Exclusive, and held through Argon2: another store may be creating
        // or replacing the file, and checking for the file and creating it
        // must be one step. An existing file could instead be read under a
        // shared lock and derived with no lock held (its nonce shows a later
        // change); that is not done, to keep one path (see `unlock`'s docs).
        let _lock = self.lock(LockMode::Exclusive)?;
        match read_file(&self.path)? {
            Some(bytes) => open_file(&bytes, passphrase),
            None => {
                let mut salt = [0u8; SALT_LEN];
                fill_random(&mut salt)?;
                let mut unlocked = Unlocked {
                    key: derive_key(passphrase, &salt, self.kdf)?,
                    salt,
                    kdf: self.kdf,
                    nonce: [0u8; NONCE_LEN],
                    entries: Entries::new(),
                };
                unlocked.nonce = self.write(&unlocked, &unlocked.entries)?;
                Ok(unlocked)
            }
        }
    }

    /// Encrypts `entries` and replaces the file atomically. Returns the
    /// nonce of the version written.
    fn write(
        &self,
        unlocked: &Unlocked,
        entries: &Entries,
    ) -> Result<[u8; NONCE_LEN], SecretError> {
        let (bytes, nonce) = seal(&unlocked.key, &unlocked.salt, unlocked.kdf, entries)?;
        write_atomic(&self.path, &bytes)?;
        Ok(nonce)
    }

    /// Brings `unlocked` up to date with the file, which another store may
    /// have written since. Call it with the lock file locked. A missing file
    /// leaves memory as it is: the next write creates the file again.
    fn refresh(&self, unlocked: &mut Unlocked) -> Result<(), SecretError> {
        let Some(bytes) = read_file(&self.path)? else {
            return Ok(());
        };
        let header = parse_header(&bytes)?;
        if header.salt != unlocked.salt || header.kdf != unlocked.kdf {
            // Created again under a new salt (and maybe another
            // passphrase): the session key can't read it.
            return Err(SecretError::Locked);
        }
        if header.nonce != unlocked.nonce {
            // Same salt and KDF settings, so the session key is the right
            // one for any file a store wrote: a failure means the file was
            // changed, not that a passphrase is wrong.
            unlocked.entries =
                decrypt(&unlocked.key, &header, &bytes).map_err(|err| match err {
                    SecretError::WrongPassphrase => SecretError::Corrupt,
                    other => other,
                })?;
            unlocked.nonce = header.nonce;
        }
        Ok(())
    }

    /// Applies `change` to a copy of the latest entries, writes the copy,
    /// and keeps it only if the write succeeded, so memory always matches
    /// the file. `change` returns false when nothing changed (no write).
    fn update(
        &self,
        key_ref: &KeyRef,
        op: &'static str,
        change: impl FnOnce(&mut Entries) -> bool,
    ) -> Result<(), SecretError> {
        let mut state = self.state();
        let result = match &mut *state {
            State::Locked => Err(SecretError::Locked),
            State::Unlocked(unlocked) => self.update_unlocked(unlocked, change),
        };
        finish(&mut state, key_ref, op, result)
    }

    fn update_unlocked(
        &self,
        unlocked: &mut Unlocked,
        change: impl FnOnce(&mut Entries) -> bool,
    ) -> Result<(), SecretError> {
        // Held from reading the file to replacing it, so no other store
        // writes in between and no write is lost.
        let _lock = self.lock(LockMode::Exclusive)?;
        self.refresh(unlocked)?;
        let mut entries = unlocked.entries.clone();
        if change(&mut entries) {
            let nonce = self.write(unlocked, &entries)?;
            unlocked.entries = entries;
            unlocked.nonce = nonce;
        }
        Ok(())
    }

    fn get_unlocked(
        &self,
        unlocked: &mut Unlocked,
        key_ref: &KeyRef,
    ) -> Result<Option<Secret>, SecretError> {
        let _lock = self.lock(LockMode::Shared)?;
        self.refresh(unlocked)?;
        Ok(unlocked
            .entries
            .get(key_ref.as_str())
            .map(|value| Secret::new(value.as_str().to_owned())))
    }

    /// Locks `secrets.enc.lock` (created if needed, owner-only on Unix).
    /// The lock is released when the returned file is dropped. Blocks while
    /// another store holds it in a conflicting mode.
    fn lock(&self, mode: LockMode) -> Result<fs::File, SecretError> {
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let file = options.open(&self.lock_path).map_err(io_error)?;
        match mode {
            LockMode::Shared => file.lock_shared(),
            LockMode::Exclusive => file.lock(),
        }
        .map_err(io_error)?;
        Ok(file)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every state change is a plain assignment after all fallible work,
        // so a poisoned lock still holds a consistent state.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for FileStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never waits for the state lock: an unlock holds it through Argon2,
        // and the thread formatting the store may hold it already.
        let locked = match self.state.try_lock() {
            Ok(state) => Some(matches!(*state, State::Locked)),
            Err(TryLockError::Poisoned(poisoned)) => {
                Some(matches!(*poisoned.into_inner(), State::Locked))
            }
            Err(TryLockError::WouldBlock) => None,
        };
        let mut out = f.debug_struct("FileStore");
        out.field("path", &self.path);
        match locked {
            Some(locked) => out.field("locked", &locked),
            None => out.field("locked", &"busy"),
        };
        out.finish()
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
        let mut state = self.state();
        let result = match &mut *state {
            State::Locked => Err(SecretError::Locked),
            State::Unlocked(unlocked) => self.get_unlocked(unlocked, key_ref),
        };
        finish(&mut state, key_ref, "get", result)
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        self.update(key_ref, "delete", |entries| {
            entries.remove(key_ref.as_str()).is_some()
        })
    }
}

/// Ends an operation: [`SecretError::Locked`] from an unlocked store means
/// the file was created again under a new salt, so the store locks itself.
/// A failure is logged with the key reference and the error kind only: at
/// debug level when the store was locked already (expected until the user
/// unlocks it, and it would warn once per key at startup), as a warning
/// otherwise.
fn finish<T>(
    state: &mut State,
    key_ref: &KeyRef,
    op: &'static str,
    result: Result<T, SecretError>,
) -> Result<T, SecretError> {
    if let Err(err) = &result {
        match (err, &*state) {
            (SecretError::Locked, State::Locked) => {
                tracing::debug!(key_ref = %key_ref, kind = %err, op, "secrets file operation failed");
            }
            (SecretError::Locked, State::Unlocked(_)) => {
                *state = State::Locked;
                tracing::warn!(
                    key_ref = %key_ref,
                    kind = %err,
                    op,
                    "the secrets file was created again under another key; the store is locked"
                );
            }
            _ => {
                tracing::warn!(key_ref = %key_ref, kind = %err, op, "secrets file operation failed");
            }
        }
    }
    result
}

fn io_error(err: io::Error) -> SecretError {
    SecretError::Io { kind: err.kind() }
}

fn fill_random(buf: &mut [u8]) -> Result<(), SecretError> {
    getrandom::fill(buf).map_err(|_| SecretError::Crypto)
}

/// `path` with `suffix` appended to its file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Derives the file key from the passphrase with Argon2id v0x13.
fn derive_key(
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<FileKey, SecretError> {
    // A file's settings are checked against bounds inside Argon2's limits
    // before this, so a rejection means the app's own settings are wrong,
    // never that the file is corrupt.
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(KEY_LEN))
        .map_err(|_| SecretError::Crypto)?;
    // Allocated before derivation, so the key is written straight into its
    // final place.
    let mut key: FileKey = Box::new(Zeroizing::new([0u8; KEY_LEN]));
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
/// a fresh random nonce, which it also returns. The header is the associated
/// data. A file over 1 MiB could not be read back, so it is refused with
/// [`SecretError::TooLarge`].
fn seal(
    key: &[u8; KEY_LEN],
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
    entries: &Entries,
) -> Result<(Vec<u8>, [u8; NONCE_LEN]), SecretError> {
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
    Ok((bytes, nonce))
}

/// Parses, checks and decrypts the file bytes.
fn open_file(bytes: &[u8], passphrase: &[u8]) -> Result<Unlocked, SecretError> {
    let header = parse_header(bytes)?;
    let key = derive_key(passphrase, &header.salt, header.kdf)?;
    let entries = decrypt(&key, &header, bytes)?;
    Ok(Unlocked {
        key,
        salt: header.salt,
        kdf: header.kdf,
        nonce: header.nonce,
        entries,
    })
}

/// Decrypts the entries of the file `bytes`, whose parsed header is `header`.
fn decrypt(key: &[u8; KEY_LEN], header: &Header, bytes: &[u8]) -> Result<Entries, SecretError> {
    let plaintext = Zeroizing::new(
        cipher(key)?
            .decrypt(
                (&header.nonce).into(),
                Payload {
                    msg: &bytes[HEADER_LEN..],
                    aad: &bytes[..HEADER_LEN],
                },
            )
            .map_err(|_| SecretError::WrongPassphrase)?,
    );
    decode_entries(&plaintext)
}

/// The plaintext: a JSON object from key reference to secret, at most
/// [`MAX_PLAINTEXT_LEN`] bytes ([`SecretError::TooLarge`] otherwise). It is
/// written into a buffer sized up front that never grows, so no unwiped copy
/// of the plaintext is freed, and that is wiped on drop.
fn encode_entries(entries: &Entries) -> Result<Zeroizing<Vec<u8>>, SecretError> {
    // Every byte of every key and value is written at least once, so a map
    // that can't fit is refused before a buffer is sized from it: a huge
    // pasted value must not make the app ask for gigabytes.
    let raw = entries.iter().fold(0usize, |sum, (key_ref, secret)| {
        sum.saturating_add(key_ref.len())
            .saturating_add(secret.len())
    });
    if raw > MAX_PLAINTEXT_LEN {
        return Err(SecretError::TooLarge);
    }
    // serde_json writes each byte of a string as at most 6 bytes (`\u001f`),
    // plus 6 bytes of quotes, colon and comma per entry and 2 for the braces.
    // With `raw` under 1 MiB this is a few MiB at most, and the buffer is
    // capped at the largest plaintext a file can hold.
    let worst = entries.iter().fold(2usize, |sum, (key_ref, secret)| {
        sum.saturating_add(6 * (key_ref.len() + secret.len()) + 6)
    });
    let mut out = Zeroizing::new(Vec::with_capacity(worst.min(MAX_PLAINTEXT_LEN)));
    let view: BTreeMap<&str, &str> = entries
        .iter()
        .map(|(key_ref, secret)| (key_ref.as_str(), secret.as_str()))
        .collect();
    // Serializing a map of strings fails only when the writer refuses a
    // write: the escaped plaintext does not fit. Anything else would not be
    // the file's fault, so it is not `Corrupt`.
    serde_json::to_writer(Bounded::new(&mut out), &view).map_err(|err| {
        if err.is_io() {
            SecretError::TooLarge
        } else {
            SecretError::Crypto
        }
    })?;
    Ok(out)
}

/// Appends to a buffer without ever growing it: a write that does not fit
/// in its capacity, or would pass [`MAX_PLAINTEXT_LEN`], fails instead.
struct Bounded<'a> {
    out: &'a mut Vec<u8>,
    limit: usize,
}

impl<'a> Bounded<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        let limit = out.capacity().min(MAX_PLAINTEXT_LEN);
        Self { out, limit }
    }
}

impl io::Write for Bounded<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.limit.saturating_sub(self.out.len()) {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.out.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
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

/// Reads the secrets file: `None` if there is none. A file over 1 MiB is
/// [`SecretError::Corrupt`], found without reading it in full.
fn read_file(path: &Path) -> Result<Option<Vec<u8>>, SecretError> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_error(err)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_LEN as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > MAX_FILE_LEN {
        return Err(SecretError::Corrupt);
    }
    Ok(Some(bytes))
}

/// Writes `bytes` to a new temp file next to `path`, named
/// `secrets.enc.<random>.tmp` so no two writers share one (owner-only on
/// Unix), syncs it, then renames it over `path`. On failure that temp file,
/// and only that one, is removed, and `path` is unchanged.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), SecretError> {
    let mut random = [0u8; 8];
    fill_random(&mut random)?;
    let temp = with_suffix(path, &format!(".{:016x}.tmp", u64::from_le_bytes(random)));
    let mut options = fs::OpenOptions::new();
    // `create_new`: if the name were taken, this fails and removes nothing.
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(&temp).map_err(io_error)?;
    if let Err(err) = write_and_sync(file, bytes).and_then(|()| fs::rename(&temp, path)) {
        let _ = fs::remove_file(&temp);
        return Err(io_error(err));
    }
    sync_parent(path);
    Ok(())
}

/// Writes and syncs `file`, then closes it (Windows can't rename an open
/// file).
fn write_and_sync(mut file: fs::File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

/// Syncs the folder that holds `path`, so the rename itself survives a power
/// loss (ext4 and similar file systems can otherwise undo it). Best effort:
/// the new file is already complete, and a failure here loses only that
/// guarantee. Unix only: Windows can't open a folder as a file.
#[cfg(unix)]
fn sync_parent(path: &Path) {
    if let Some(parent) = path.parent()
        && let Ok(folder) = fs::File::open(parent)
    {
        let _ = folder.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::super::test_support::{LogCapture, TestDir, contains_bytes, read_all_files};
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

    fn read(store: &FileStore, key_ref: &KeyRef) -> Option<String> {
        store
            .get(key_ref)
            .expect("get succeeds")
            .map(|secret| secret.expose().to_owned())
    }

    /// The temp files (`*.tmp`) in `dir`.
    fn temp_files(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .expect("read the test folder")
            .map(|entry| entry.expect("a folder entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
            .collect()
    }

    /// Two stores on one file, as two app instances (or two `open` calls)
    /// have: each sees the other's writes, and neither write is lost.
    #[test]
    fn two_stores_on_one_file_keep_each_others_writes() {
        let dir = TestDir::new("file-two-stores");
        let first = unlocked_store(&dir);
        let second = unlocked_store(&dir);
        let a = KeyRef::for_server(&"srv-a");
        let b = KeyRef::for_server(&"srv-b");

        first.put(&a, &pass("value-a")).expect("put a");
        second.put(&b, &pass("value-b")).expect("put b");
        assert_eq!(
            read(&first, &b).as_deref(),
            Some("value-b"),
            "the first store sees the second store's put"
        );
        assert_eq!(
            read(&second, &a).as_deref(),
            Some("value-a"),
            "the second store's put kept the first store's entry"
        );

        second.delete(&a).expect("delete a");
        assert_eq!(read(&first, &a), None, "the first store sees the delete");
        first.put(&a, &pass("value-a2")).expect("put a again");

        let reopened = unlocked_store(&dir);
        assert_eq!(read(&reopened, &a).as_deref(), Some("value-a2"));
        assert_eq!(read(&reopened, &b).as_deref(), Some("value-b"));
    }

    /// Writers on many threads, each with its own store on one file: every
    /// put survives, the file still decrypts, and no temp file is left.
    #[test]
    fn concurrent_writers_lose_nothing() {
        const WRITERS: usize = 8;
        const PUTS: usize = 5;
        let dir = TestDir::new("file-concurrent");
        drop(unlocked_store(&dir));
        let key = |w: usize, p: usize| KeyRef::for_server(&format!("srv-{w}-{p}"));
        std::thread::scope(|scope| {
            for w in 0..WRITERS {
                let dir = &dir;
                scope.spawn(move || {
                    let store = unlocked_store(dir);
                    for p in 0..PUTS {
                        store
                            .put(&key(w, p), &pass(&format!("value-{w}-{p}")))
                            .expect("put");
                    }
                });
            }
        });

        let store = unlocked_store(&dir);
        for w in 0..WRITERS {
            for p in 0..PUTS {
                assert_eq!(
                    read(&store, &key(w, p)),
                    Some(format!("value-{w}-{p}")),
                    "writer {w}, put {p}"
                );
            }
        }
        assert_eq!(temp_files(dir.path()), Vec::<PathBuf>::new());
    }

    /// A write never removes a temp file it did not create: it could be
    /// another writer's file, half written.
    #[test]
    fn writes_leave_other_writers_temp_files_alone() {
        let dir = TestDir::new("file-temp-decoy");
        let store = unlocked_store(&dir);
        let decoy = dir.path().join("secrets.enc.tmp");
        std::fs::write(&decoy, b"another writer").expect("write the decoy");
        store
            .put(&KeyRef::for_server(&"srv"), &pass("v"))
            .expect("put");
        assert_eq!(
            std::fs::read(&decoy).expect("the decoy is still there"),
            b"another writer"
        );
    }

    /// A file over 1 MiB is not a secrets file: it is rejected as corrupt.
    #[test]
    fn oversized_file_is_rejected_as_corrupt() {
        let dir = TestDir::new("file-oversized");
        unlocked_store(&dir)
            .put(&KeyRef::for_server(&"srv"), &pass("v"))
            .expect("put");
        let path = dir.path().join("secrets.enc");
        let mut bytes = std::fs::read(&path).expect("read");
        bytes.resize(1024 * 1024 + 1, 0);
        std::fs::write(&path, &bytes).expect("write the oversized file");

        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        let err = store
            .unlock(&pass(PASSPHRASE))
            .expect_err("an oversized file is rejected");
        assert!(matches!(err, SecretError::Corrupt), "{err:?}");
        assert!(store.is_locked());
    }

    /// A write that would make the file bigger than a file may be when it
    /// is read back fails, and changes nothing.
    #[test]
    fn write_over_size_cap_fails_and_keeps_the_file() {
        let dir = TestDir::new("file-too-large");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        let huge_ref = KeyRef::for_server(&"srv-huge");
        store.put(&key_ref, &pass("small")).expect("put");

        // Too large is its own error, so the caller can tell "this key is
        // too long" from a disk failure.
        let err = store
            .put(&huge_ref, &pass(&"x".repeat(1024 * 1024)))
            .expect_err("a file over 1 MiB is not written");
        assert!(matches!(err, SecretError::TooLarge), "{err:?}");
        assert_eq!(read(&store, &key_ref).as_deref(), Some("small"));
        assert_eq!(read(&store, &huge_ref), None);
        let reopened = unlocked_store(&dir);
        assert_eq!(read(&reopened, &key_ref).as_deref(), Some("small"));
        assert_eq!(read(&reopened, &huge_ref), None);
    }

    /// The size cap is checked before the plaintext buffer is sized from
    /// the entries: a huge pasted value must not make the app ask for
    /// gigabytes (a failed allocation aborts the process). Values that fit
    /// raw but not once escaped as JSON are refused as well.
    #[test]
    fn oversized_entries_fail_before_the_plaintext_is_built() {
        let entries_with = |value: String| {
            let mut entries = Entries::new();
            entries.insert("waha-api-key/srv".to_owned(), Zeroizing::new(value));
            entries
        };
        let raw = encode_entries(&entries_with("x".repeat(MAX_FILE_LEN)));
        assert!(
            matches!(raw, Err(SecretError::TooLarge)),
            "raw bytes over the cap"
        );
        // 200,000 control characters fit raw, but JSON writes each as
        // `\u0001`, six bytes.
        let escaped = encode_entries(&entries_with("\u{1}".repeat(200_000)));
        assert!(
            matches!(escaped, Err(SecretError::TooLarge)),
            "escaped bytes over the cap"
        );
        // Under the cap, escapes and all, the plaintext is built.
        let fits = encode_entries(&entries_with("\u{1}".repeat(100_000))).expect("fits");
        assert!(fits.len() > 600_000, "{}", fits.len());
        assert!(fits.len() <= MAX_FILE_LEN - HEADER_LEN - TAG_LEN);
    }

    /// A store that is unlocked has the right key for every file a store
    /// with the same salt wrote. A file that then fails to decrypt was
    /// changed: it is corrupt. "Wrong passphrase" would invite a prompt
    /// that can't help.
    #[test]
    fn changed_file_is_corrupt_for_an_unlocked_store() {
        let dir = TestDir::new("file-refresh-corrupt");
        let store = unlocked_store(&dir);
        let other = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        // A write by the other store gives the file a nonce this store has
        // not seen, so its next call decrypts the file again.
        other.put(&key_ref, &pass("v")).expect("put");
        let mut bytes = std::fs::read(store.path()).expect("read");
        bytes[HEADER_LEN] ^= 0x01;
        std::fs::write(store.path(), &bytes).expect("write the changed file");

        let got = store.get(&key_ref).map(|secret| secret.is_some());
        assert!(matches!(got, Err(SecretError::Corrupt)), "{got:?}");
        let put = store.put(&key_ref, &pass("w"));
        assert!(matches!(put, Err(SecretError::Corrupt)), "{put:?}");
        assert!(!store.is_locked(), "the session key is still right");
    }

    /// Until the passphrase prompt exists, a locked store is the expected
    /// state on Linux without a Secret Service, so its `Locked` errors log
    /// at debug level, not as a warning for every key read at startup. A
    /// store that locks itself (the file was created again) still warns.
    #[test]
    fn locked_store_logs_at_debug_and_a_store_that_locks_itself_warns() {
        let dir = TestDir::new("file-locked-log");
        let key_ref = KeyRef::for_server(&"srv");
        let store = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        let logs = LogCapture::default();
        logs.run(|| {
            let _ = store.get(&key_ref);
            let _ = store.put(&key_ref, &pass("v"));
            let _ = store.delete(&key_ref);
        });
        let text = logs.text();
        let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(lines.len(), 3, "one line per call: {text}");
        for line in &lines {
            assert!(line.starts_with("DEBUG"), "{text}");
            assert!(line.contains(key_ref.as_str()), "{text}");
        }

        store.unlock(&pass(PASSPHRASE)).expect("unlock");
        std::fs::remove_file(store.path()).expect("remove the file");
        FileStore::with_kdf_params(dir.path(), TEST_KDF)
            .unlock(&pass("another passphrase"))
            .expect("creates a new file");
        let logs = LogCapture::default();
        let err = logs
            .run(|| store.get(&key_ref))
            .expect_err("the store locks itself");
        assert!(matches!(err, SecretError::Locked), "{err:?}");
        let text = logs.text();
        assert!(
            text.lines()
                .any(|line| line.starts_with("WARN") && line.contains(key_ref.as_str())),
            "{text}"
        );
    }

    /// Settings Argon2 rejects come from the app, not the file, so they are
    /// a crypto error, never "the file is corrupt".
    #[test]
    fn invalid_configured_kdf_is_a_crypto_error_not_corrupt() {
        let dir = TestDir::new("file-bad-kdf");
        let bad = KdfParams {
            m_cost_kib: 1,
            t_cost: 1,
            p_cost: 1,
        };
        let store = FileStore::with_kdf_params(dir.path(), bad);
        let err = store
            .unlock(&pass(PASSPHRASE))
            .expect_err("Argon2 rejects the settings");
        assert!(matches!(err, SecretError::Crypto), "{err:?}");
        assert!(!store.path().exists(), "no secrets file is created");
    }

    /// If the file is created again under a new salt (deleted, then another
    /// store unlocked the folder, maybe with another passphrase), the session
    /// key can't read it. The store locks itself; it must neither serve its
    /// old entries nor write them over the new file.
    #[test]
    fn file_created_again_under_new_salt_locks_the_store() {
        let dir = TestDir::new("file-recreated");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        store.put(&key_ref, &pass("old")).expect("put");

        std::fs::remove_file(store.path()).expect("remove the file");
        let other = FileStore::with_kdf_params(dir.path(), TEST_KDF);
        other
            .unlock(&pass("another passphrase"))
            .expect("creates a new file");
        other.put(&key_ref, &pass("new")).expect("put");

        let got = store
            .get(&key_ref)
            .map(|s| s.map(|s| s.expose().to_owned()));
        assert!(matches!(got, Err(SecretError::Locked)), "{got:?}");
        assert!(store.is_locked());
        assert!(matches!(
            store.put(&key_ref, &pass("old again")),
            Err(SecretError::Locked)
        ));
        store
            .unlock(&pass("another passphrase"))
            .expect("unlock the new file");
        assert_eq!(read(&store, &key_ref).as_deref(), Some("new"));
    }

    /// `Debug` must not wait for the state lock: an unlock (Argon2) on
    /// another thread holds it for a long time, and formatting the store on
    /// a thread that holds it would deadlock.
    #[test]
    fn debug_does_not_wait_for_a_busy_store() {
        let dir = TestDir::new("file-debug-busy");
        let store = std::sync::Arc::new(unlocked_store(&dir));
        let (tx, rx) = std::sync::mpsc::channel();
        let guard = store.state();
        let shared = std::sync::Arc::clone(&store);
        let formatter = std::thread::spawn(move || {
            let _ = tx.send(format!("{shared:?}"));
        });
        // A deadlock guard, not a delay: when Debug is right, it returns at once.
        let debug = rx.recv_timeout(std::time::Duration::from_secs(10));
        drop(guard);
        formatter
            .join()
            .expect("the formatting thread does not panic");
        let debug = debug.expect("Debug returns while the store is busy");
        assert!(debug.contains("locked: \"busy\""), "{debug}");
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

    /// `parse_header` and `open_file` read untrusted bytes from disk. Every
    /// single-byte change to a valid file (two masks per byte) and every
    /// truncation fails without a panic, and nothing decrypts. The file is
    /// small enough to try every byte, so this needs no proptest.
    #[test]
    fn every_byte_change_or_truncation_fails_to_open() {
        let dir = TestDir::new("file-every-byte");
        let store = unlocked_store(&dir);
        store
            .put(&KeyRef::for_server(&"srv"), &pass("the-secret"))
            .expect("put");
        let good = std::fs::read(store.path()).expect("read");
        assert!(open_file(&good, PASSPHRASE.as_bytes()).is_ok());
        let fails = |bytes: &[u8]| {
            matches!(
                open_file(bytes, PASSPHRASE.as_bytes()),
                Err(SecretError::Corrupt | SecretError::WrongPassphrase)
            )
        };
        for at in 0..good.len() {
            for mask in [0x01u8, 0x80] {
                let mut bytes = good.clone();
                bytes[at] ^= mask;
                assert!(fails(&bytes), "byte {at} ^ {mask:#04x}");
            }
        }
        for len in 0..good.len() {
            assert!(fails(&good[..len]), "truncated to {len} bytes");
        }
    }

    /// Random bytes never open and never panic: half of them raw, half
    /// behind a header this app could have written (cheap KDF settings),
    /// so they reach key derivation and the cipher. A fixed xorshift seed
    /// keeps the run the same every time.
    #[test]
    fn random_bytes_never_open() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let header = encode_header(TEST_KDF, &[0u8; SALT_LEN], &[0u8; NONCE_LEN]);
        for case in 0..2_000 {
            let len = usize::try_from(next() % 160).expect("under 160");
            let mut bytes: Vec<u8> = (0..len).map(|_| next().to_le_bytes()[0]).collect();
            if case % 2 == 1 {
                let keep = OFFSET_SALT.min(len);
                bytes[..keep].copy_from_slice(&header[..keep]);
            }
            let result = open_file(&bytes, PASSPHRASE.as_bytes()).map(|_| ());
            assert!(
                matches!(
                    result,
                    Err(SecretError::Corrupt | SecretError::WrongPassphrase)
                ),
                "case {case}, {len} bytes: {result:?}"
            );
        }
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
        let (bytes, _nonce) = seal(&key, &salt, kdf, &Entries::new()).expect("seal");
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
            let mut names: Vec<String> = files
                .iter()
                .filter_map(|(path, _)| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            // The empty lock file may sit next to the secrets file.
            names.retain(|name| name != "secrets.enc.lock");
            assert_eq!(names, ["secrets.enc"], "{step}: no temp files left");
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

    /// A write whose final rename fails removes the temp file it wrote and
    /// leaves the target as it was. A non-empty folder at the target makes
    /// the rename fail on Linux, macOS and Windows.
    #[test]
    fn failed_rename_removes_its_temp_file_and_keeps_the_target() {
        let dir = TestDir::new("file-failed-rename");
        let target = dir.path().join("secrets.enc");
        std::fs::create_dir(&target).expect("a folder where the file goes");
        std::fs::write(target.join("kept"), b"kept").expect("a file in the folder");

        let err = write_atomic(&target, b"new contents").expect_err("the rename fails");
        assert!(matches!(err, SecretError::Io { .. }), "{err:?}");
        assert_eq!(
            temp_files(dir.path()),
            Vec::<PathBuf>::new(),
            "the temp file is removed"
        );
        assert!(target.is_dir(), "the target is still the folder");
        assert_eq!(
            std::fs::read(target.join("kept")).expect("the folder's file"),
            b"kept"
        );
    }

    /// Every change reads the file first (another store may have written
    /// it). When that read fails, the change fails before it writes, and
    /// memory keeps the last saved state.
    #[test]
    fn failed_read_keeps_memory_unchanged() {
        let dir = TestDir::new("file-failed-read");
        let store = unlocked_store(&dir);
        let key_ref = KeyRef::for_server(&"srv");
        let other = KeyRef::for_server(&"srv-other");
        store.put(&key_ref, &pass("old")).expect("put");

        // A folder where the file was makes reading the file fail.
        std::fs::remove_file(store.path()).expect("remove the file");
        std::fs::create_dir(store.path()).expect("a folder in its place");

        let err = store
            .put(&key_ref, &pass("new"))
            .expect_err("reading the file fails");
        assert!(matches!(err, SecretError::Io { .. }), "{err:?}");
        assert!(store.put(&other, &pass("x")).is_err());
        assert!(store.delete(&key_ref).is_err());

        // With the file gone, the store has only its memory, which must
        // still hold the last saved state.
        std::fs::remove_dir(store.path()).expect("remove the folder");
        assert_eq!(
            read(&store, &key_ref).as_deref(),
            Some("old"),
            "memory keeps the last saved state"
        );
        assert_eq!(read(&store, &other), None);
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
