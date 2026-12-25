//! The content-addressed media cache (spec M3-12, R1; Plan §4.6).
//!
//! A file lives at `<root>/media/{hash[0..2]}/{hash}`, where `hash` is the
//! lowercase hex SHA-256 of its bytes, so identical bytes are stored once.
//! Its variants sit next to it, as `{hash}-thumb` and `{hash}-preview`,
//! without an extension: the app reads them by their content.
//!
//! A download goes to a temp file under `<root>/media/tmp/` first, hashed as
//! it is written ([`Incoming`]), and is renamed to its hash only when it is
//! whole, so a crash never leaves a partial file under a hash name. A temp
//! file that is dropped is deleted.
//!
//! File work goes through `tokio::fs`, off the async threads.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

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
        let _ = (self.temp_dir(), limit);
        Err(CacheError::Io(io::ErrorKind::Unsupported.into()))
    }

    /// Deletes the file with this hash and its variants. A file that is gone
    /// already is no error.
    ///
    /// # Errors
    ///
    /// [`CacheError::Busy`] when the OS won't delete one of them now. The
    /// others are deleted.
    pub async fn remove(&self, hash: &ContentHash) -> Result<(), CacheError> {
        let _ = hash;
        Ok(())
    }

    /// Deletes what is left in the temp folder, as after a crash. Returns
    /// how many files it deleted. Call it before the first download.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the folder can't be read.
    pub async fn clear_temp(&self) -> Result<usize, CacheError> {
        Ok(0)
    }
}

/// A download on its way into the cache: a temp file and the hash of what
/// was written so far. Dropping it deletes the temp file.
pub struct Incoming {
    written: u64,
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
        let _ = chunk;
        Ok(())
    }

    /// Moves the whole file to its hash's name. When that file is there
    /// already, the temp file is deleted instead: the bytes are stored once.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the file can't be flushed or moved.
    pub async fn finish(self) -> Result<Stored, CacheError> {
        Err(CacheError::Io(io::ErrorKind::Unsupported.into()))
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
