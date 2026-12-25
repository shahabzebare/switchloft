//! The content-addressed media cache (spec M3-12, R1; Plan §4.6).
//!
//! A file lives at `<root>/media/{hash[0..2]}/{hash}`, where `hash` is the
//! lowercase hex SHA-256 of its bytes, so identical bytes are stored once.
//! Its variants sit next to it, as `{hash}-thumb` and `{hash}-preview`,
//! without an extension: the app reads them by their content.
//!
//! A download goes to a temp file under `<root>/media/tmp/` first, hashed as
//! it is written ([`Incoming`]), and is renamed to its hash only when it is
//! whole ([`Sealed::place`]), so a crash never leaves a partial file under a
//! hash name. A variant is made in the temp folder too, and placed the same
//! way, once. A temp file that is dropped is deleted, and what a crash left
//! there goes at the next start ([`MediaCache::clear_temp`]).
//!
//! File work goes through `tokio::fs`, off the async threads.

use std::fmt::{self, Write as _};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// Numbers the temp files of this process.
static TEMP_FILES: AtomicU64 = AtomicU64::new(0);

/// How many hex digits a [`ContentHash`] has.
pub const HASH_LEN: usize = 64;

/// The SHA-256 of a file's bytes: 64 lowercase hex digits. Parsed at the
/// boundary, so a path made from it never leaves the cache's folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentHash(String);

impl ContentHash {
    /// The hash in `text`, when it is 64 lowercase hex digits.
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == HASH_LEN
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        valid.then(|| Self(text.to_owned()))
    }

    /// The hex digits.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 8 digits, for a debug log line.
    pub fn short(&self) -> &str {
        &self.0[..8]
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A smaller copy of an image, made from the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Variant {
    /// About 32 pixels on its long edge: the blur-up placeholder.
    Thumb,
    /// About 480 pixels on its long edge: what a bubble shows.
    Preview,
}

impl Variant {
    /// Every variant.
    pub const ALL: [Self; 2] = [Self::Thumb, Self::Preview];

    /// What its file name adds to the hash.
    fn suffix(self) -> &'static str {
        match self {
            Self::Thumb => "-thumb",
            Self::Preview => "-preview",
        }
    }
}

/// Why the cache failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CacheError {
    /// The file has more bytes than its download may have.
    #[error("the file is larger than {limit} bytes")]
    TooLarge {
        /// The most it may have.
        limit: u64,
    },
    /// The OS won't delete a file now, as Windows does while a viewer has it
    /// open. Try again later.
    #[error("a file of it can't be deleted now")]
    Busy,
    /// Reading or writing a file failed.
    #[error("media cache I/O failed")]
    Io(#[source] io::Error),
}

/// The media cache under one folder. Clones share it.
#[derive(Debug, Clone)]
pub struct MediaCache {
    /// `<root>/media`.
    dir: PathBuf,
}

impl MediaCache {
    /// The cache in `<root>/media`. Nothing is created before the first
    /// download.
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            dir: root.as_ref().join("media"),
        }
    }

    /// `<root>/media`.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the file with this hash is.
    pub fn path(&self, hash: &ContentHash) -> PathBuf {
        self.dir.join(&hash.as_str()[..2]).join(hash.as_str())
    }

    /// Where the file's `variant` is.
    pub fn variant_path(&self, hash: &ContentHash, variant: Variant) -> PathBuf {
        self.dir
            .join(&hash.as_str()[..2])
            .join(format!("{}{}", hash.as_str(), variant.suffix()))
    }

    /// Where temp files are written.
    fn temp_dir(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    /// Starts a download into a temp file, which may have at most `limit`
    /// bytes.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the temp file can't be made.
    pub async fn incoming(&self, limit: Option<u64>) -> Result<Incoming, CacheError> {
        let dir = self.temp_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(CacheError::Io)?;
        loop {
            let number = TEMP_FILES.fetch_add(1, Ordering::Relaxed);
            let temp = dir.join(format!("{}-{number}.part", std::process::id()));
            let opened = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .await;
            match opened {
                Ok(file) => {
                    return Ok(Incoming {
                        file: Some(file),
                        temp: Some(temp),
                        hasher: Sha256::new(),
                        written: 0,
                        limit,
                        cache: self.clone(),
                    });
                }
                // Left by an earlier run with the same process id.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(CacheError::Io(error)),
            }
        }
    }

    /// Deletes the file with this hash and its variants. A file that is gone
    /// already is no error.
    ///
    /// # Errors
    ///
    /// [`CacheError::Busy`] when the OS won't delete one of them now. The
    /// others are deleted.
    pub async fn remove(&self, hash: &ContentHash) -> Result<(), CacheError> {
        let mut busy = false;
        let paths = Variant::ALL
            .map(|variant| self.variant_path(hash, variant))
            .into_iter()
            .chain([self.path(hash)]);
        for path in paths {
            match tokio::fs::remove_file(&path).await {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                // Windows: open in a viewer. Elsewhere: a folder that may not
                // change. Either way it stays, and the next eviction tries.
                Err(error) => {
                    tracing::debug!(hash = hash.short(), kind = ?error.kind(), "a cached file can't be deleted now");
                    busy = true;
                }
            }
        }
        if busy { Err(CacheError::Busy) } else { Ok(()) }
    }

    /// A new path in the temp folder, for a file made next to the cache,
    /// such as a variant: nothing is there yet. The folder is made.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the folder can't be made.
    pub async fn temp_path(&self) -> Result<PathBuf, CacheError> {
        let dir = self.temp_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(CacheError::Io)?;
        let number = TEMP_FILES.fetch_add(1, Ordering::Relaxed);
        Ok(dir.join(format!("{}-{number}.part", std::process::id())))
    }

    /// Moves the file at `temp`, made by [`MediaCache::temp_path`], to be
    /// `hash`'s `variant`, unless that is there already: then `temp` is
    /// deleted. Returns whether it moved it.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when it can't be moved; `temp` is deleted then.
    pub async fn place_variant(
        &self,
        temp: &Path,
        hash: &ContentHash,
        variant: Variant,
    ) -> Result<bool, CacheError> {
        let placed = place(temp, &self.variant_path(hash, variant)).await;
        if !matches!(placed, Ok(true)) {
            let _ = tokio::fs::remove_file(temp).await;
        }
        placed.map_err(CacheError::Io)
    }

    /// Deletes what is left in the temp folder, as after a crash. Returns
    /// how many files it deleted. Call it before the first download.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the folder can't be read.
    pub async fn clear_temp(&self) -> Result<usize, CacheError> {
        let mut entries = match tokio::fs::read_dir(self.temp_dir()).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(CacheError::Io(error)),
        };
        let mut cleared = 0;
        while let Some(entry) = entries.next_entry().await.map_err(CacheError::Io)? {
            if tokio::fs::remove_file(entry.path()).await.is_ok() {
                cleared += 1;
            }
        }
        Ok(cleared)
    }
}

/// A download on its way into the cache: a temp file and the hash of what
/// was written so far. Dropping it deletes the temp file.
pub struct Incoming {
    /// `None` once the download is over.
    file: Option<tokio::fs::File>,
    /// `None` once the temp file is renamed or deleted.
    temp: Option<PathBuf>,
    hasher: Sha256,
    written: u64,
    limit: Option<u64>,
    cache: MediaCache,
}

impl Drop for Incoming {
    /// Deletes the temp file of a download that didn't finish. A blocking
    /// thread does it when there is a runtime, so nothing waits here.
    fn drop(&mut self) {
        let Some(temp) = self.temp.take() else {
            return;
        };
        // The file closes first, so Windows lets it go.
        drop(self.file.take());
        remove_later(temp);
    }
}

/// Deletes `path` on a blocking thread when there is a runtime, so nothing
/// waits for it, and at once otherwise.
fn remove_later(path: PathBuf) {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => {
            runtime.spawn_blocking(move || {
                let _ = std::fs::remove_file(path);
            });
        }
        Err(_) => {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Incoming")
            .field("written", &self.written)
            .finish_non_exhaustive()
    }
}

impl Incoming {
    /// How many bytes were written so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Writes the next chunk of the file.
    ///
    /// # Errors
    ///
    /// [`CacheError::TooLarge`] when the file would have more bytes than its
    /// limit: nothing of the chunk is written, and the download is over.
    /// [`CacheError::Io`] when the write fails.
    pub async fn write(&mut self, chunk: &[u8]) -> Result<(), CacheError> {
        let total = self
            .written
            .saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
        if let Some(limit) = self.limit
            && total > limit
        {
            self.discard().await;
            return Err(CacheError::TooLarge { limit });
        }
        let file = self.file.as_mut().ok_or_else(over)?;
        file.write_all(chunk).await.map_err(CacheError::Io)?;
        self.hasher.update(chunk);
        self.written = total;
        Ok(())
    }

    /// Closes and deletes the temp file: the download is over.
    async fn discard(&mut self) {
        if let Some(mut file) = self.file.take() {
            // Waits for tokio's write in the background, which holds the
            // file open.
            let _ = file.flush().await;
        }
        if let Some(temp) = self.temp.take() {
            let _ = tokio::fs::remove_file(temp).await;
        }
    }

    /// Ends the download: the file is flushed to disk and its hash known,
    /// but it is still the temp file, until [`Sealed::place`]. Dropping
    /// what it returns deletes the temp file.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the file can't be flushed.
    pub async fn seal(mut self) -> Result<Sealed, CacheError> {
        let mut file = self.file.take().ok_or_else(over)?;
        let flushed = async {
            file.flush().await?;
            file.sync_data().await
        };
        if let Err(error) = flushed.await {
            // Dropping `self` deletes the temp file.
            return Err(CacheError::Io(error));
        }
        drop(file);
        let digest = std::mem::take(&mut self.hasher).finalize();
        let mut hex = String::with_capacity(HASH_LEN);
        for byte in digest.iter() {
            // Writing to a String can't fail.
            let _ = write!(hex, "{byte:02x}");
        }
        Ok(Sealed {
            hash: ContentHash(hex),
            bytes: self.written,
            temp: self.temp.take(),
            cache: self.cache.clone(),
        })
    }

    /// Moves the whole file to its hash's name. When that file is there
    /// already, the temp file is deleted instead: the bytes are stored once.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the file can't be flushed or moved.
    pub async fn finish(self) -> Result<Stored, CacheError> {
        self.seal().await?.place().await
    }
}

/// Moves `temp` to `path`, unless `path` is there already. Returns whether
/// it moved it: `false` means the same bytes were there.
async fn place(temp: &Path, path: &Path) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    if tokio::fs::try_exists(path).await? {
        return Ok(false);
    }
    match tokio::fs::rename(temp, path).await {
        Ok(()) => Ok(true),
        // Another download of the same bytes got there first and has it
        // open (Windows won't replace a file that is open).
        Err(_) if tokio::fs::try_exists(path).await.unwrap_or(false) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The error for a download that is over already.
fn over() -> CacheError {
    CacheError::Io(io::Error::other("the download is over"))
}

/// A whole download with its hash, still in its temp file: see
/// [`Incoming::seal`]. Dropping it deletes the temp file.
pub struct Sealed {
    hash: ContentHash,
    bytes: u64,
    /// `None` once it is placed or deleted.
    temp: Option<PathBuf>,
    cache: MediaCache,
}

impl Drop for Sealed {
    /// Deletes the temp file of a download that wasn't placed, on a
    /// blocking thread when there is a runtime.
    fn drop(&mut self) {
        if let Some(temp) = self.temp.take() {
            remove_later(temp);
        }
    }
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealed")
            .field("hash", &self.hash.short())
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl Sealed {
    /// The SHA-256 of its bytes.
    pub fn hash(&self) -> &ContentHash {
        &self.hash
    }

    /// How many bytes it has.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Moves it to its hash's name, unless that file is there already: then
    /// the temp file is deleted, and the bytes are stored once.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when it can't be moved. The temp file is deleted.
    pub async fn place(mut self) -> Result<Stored, CacheError> {
        let path = self.cache.path(&self.hash);
        // Kept until it is placed: a call cancelled meanwhile leaves the
        // temp file to the drop.
        let temp = self.temp.clone().ok_or_else(over)?;
        let placed = place(&temp, &path).await;
        if !matches!(placed, Ok(true)) {
            let _ = tokio::fs::remove_file(&temp).await;
        }
        self.temp = None;
        Ok(Stored {
            new: placed.map_err(CacheError::Io)?,
            hash: self.hash.clone(),
            path,
            bytes: self.bytes,
        })
    }
}

/// A file in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The SHA-256 of its bytes.
    pub hash: ContentHash,
    /// Where it is.
    pub path: PathBuf,
    /// How many bytes it has.
    pub bytes: u64,
    /// Whether this download put it there. `false` when the same bytes were
    /// there already.
    pub new: bool,
}

#[cfg(test)]
mod tests;
