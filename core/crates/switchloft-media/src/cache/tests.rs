//! The content-addressed cache (spec M3-12, R1 and AC3).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

/// The SHA-256 of `hello world`.
const HELLO: &str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-media-cache-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hash(text: &str) -> ContentHash {
    ContentHash::parse(text).expect("a hash")
}

/// The names of the files in `dir`, sorted; none when it doesn't exist.
fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

async fn store(cache: &MediaCache, chunks: &[&[u8]]) -> Stored {
    let mut incoming = cache.incoming(None).await.expect("starts");
    for chunk in chunks {
        incoming.write(chunk).await.expect("writes");
    }
    incoming.finish().await.expect("finishes")
}

/// R1: a file is named by the SHA-256 of its bytes, under its first two
/// digits, and the temp file is gone once it is renamed.
#[tokio::test]
async fn a_file_is_named_by_the_sha256_of_its_bytes() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let stored = store(&cache, &[b"hello ", b"world"]).await;
    assert_eq!(stored.hash, hash(HELLO));
    assert_eq!(stored.bytes, 11);
    assert!(stored.new);
    assert_eq!(stored.path, dir.0.join("media").join("b9").join(HELLO));
    assert_eq!(cache.path(&stored.hash), stored.path);
    assert_eq!(std::fs::read(&stored.path).expect("reads"), b"hello world");
    assert_eq!(
        names(&dir.0.join("media").join("tmp")),
        Vec::<String>::new()
    );
}

/// R1, AC3: identical bytes are stored once.
#[tokio::test]
async fn identical_bytes_are_stored_once() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let first = store(&cache, &[b"hello world"]).await;
    let second = store(&cache, &[b"hello", b" world"]).await;
    assert_eq!(second.hash, first.hash);
    assert_eq!(second.path, first.path);
    assert!(first.new && !second.new);
    assert_eq!(names(&dir.0.join("media").join("b9")), [HELLO]);
    assert_eq!(
        names(&dir.0.join("media").join("tmp")),
        Vec::<String>::new()
    );
}

/// A download past its limit is too large, writes nothing more and leaves
/// no temp file.
#[tokio::test]
async fn past_its_limit_a_download_is_too_large_and_leaves_nothing() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let mut incoming = cache.incoming(Some(10)).await.expect("starts");
    incoming.write(b"123456").await.expect("under the limit");
    incoming.write(b"7890").await.expect("at the limit");
    assert_eq!(incoming.written(), 10);
    let error = incoming.write(b"1").await.expect_err("past the limit");
    assert!(
        matches!(error, CacheError::TooLarge { limit: 10 }),
        "{error:?}"
    );
    drop(incoming);
    assert_eq!(
        names(&dir.0.join("media").join("tmp")),
        Vec::<String>::new()
    );
    assert_eq!(names(&dir.0.join("media")), ["tmp"]);
}

/// A download that is dropped before its end leaves no temp file.
#[tokio::test]
async fn a_dropped_download_leaves_no_temp_file() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let mut incoming = cache.incoming(None).await.expect("starts");
    incoming.write(b"partial").await.expect("writes");
    assert_eq!(names(&dir.0.join("media").join("tmp")).len(), 1);
    drop(incoming);
    let tmp = dir.0.join("media").join("tmp");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !names(&tmp).is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the temp file goes");
}

/// The variants sit next to the original, without an extension.
#[test]
fn variants_sit_next_to_the_original() {
    let cache = MediaCache::new("/cache");
    let hash = hash(HELLO);
    let folder = Path::new("/cache").join("media").join("b9");
    assert_eq!(cache.path(&hash), folder.join(HELLO));
    assert_eq!(
        cache.variant_path(&hash, Variant::Thumb),
        folder.join(format!("{HELLO}-thumb"))
    );
    assert_eq!(
        cache.variant_path(&hash, Variant::Preview),
        folder.join(format!("{HELLO}-preview"))
    );
}

/// Only 64 lowercase hex digits are a hash.
#[test]
fn a_hash_is_64_lowercase_hex_digits() {
    assert_eq!(hash(HELLO).as_str(), HELLO);
    assert_eq!(hash(HELLO).short(), "b94d27b9");
    for bad in [
        "",
        &HELLO[..63],
        &format!("{HELLO}0"),
        &HELLO.to_uppercase(),
        &format!("../{}", &HELLO[3..]),
        &HELLO.replace('b', "g"),
    ] {
        assert_eq!(ContentHash::parse(bad), None, "{bad}");
    }
}

/// Removing a file takes its variants too, and a file that is gone already
/// is no error.
#[tokio::test]
async fn remove_takes_the_file_and_its_variants() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let stored = store(&cache, &[b"hello world"]).await;
    for variant in Variant::ALL {
        std::fs::write(cache.variant_path(&stored.hash, variant), b"v").expect("writes");
    }
    assert_eq!(names(&dir.0.join("media").join("b9")).len(), 3);
    cache.remove(&stored.hash).await.expect("removes");
    assert_eq!(names(&dir.0.join("media").join("b9")), Vec::<String>::new());
    cache.remove(&stored.hash).await.expect("gone already");
}

/// A file the OS won't delete is `Busy`, and stays until it can go.
#[cfg(unix)]
#[tokio::test]
async fn a_file_the_os_wont_delete_is_busy() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let stored = store(&cache, &[b"hello world"]).await;
    let folder = dir.0.join("media").join("b9");
    let mode = |mode: u32| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode))
            .expect("sets the mode");
    };
    mode(0o555);
    let busy = cache.remove(&stored.hash).await;
    mode(0o755);
    assert!(matches!(busy, Err(CacheError::Busy)), "{busy:?}");
    assert!(stored.path.exists(), "it stays");
    cache.remove(&stored.hash).await.expect("removes now");
    assert!(!stored.path.exists());
}

/// A file the OS won't delete is `Busy`, and stays until it can go: on
/// Windows, a file open without delete sharing, as a viewer holds it.
#[cfg(windows)]
#[tokio::test]
async fn a_file_the_os_wont_delete_is_busy() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let stored = store(&cache, &[b"hello world"]).await;
    let viewer = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&stored.path)
        .expect("opens");
    let busy = cache.remove(&stored.hash).await;
    drop(viewer);
    assert!(matches!(busy, Err(CacheError::Busy)), "{busy:?}");
    assert!(stored.path.exists(), "it stays");
    cache.remove(&stored.hash).await.expect("removes now");
    assert!(!stored.path.exists());
}

/// What a crash left in the temp folder goes before the first download.
#[tokio::test]
async fn clear_temp_deletes_what_a_crash_left() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    assert_eq!(cache.clear_temp().await.expect("no folder yet"), 0);
    let tmp = dir.0.join("media").join("tmp");
    std::fs::create_dir_all(&tmp).expect("creates");
    std::fs::write(tmp.join("a.part"), b"half").expect("writes");
    std::fs::write(tmp.join("b.part"), b"half").expect("writes");
    assert_eq!(cache.clear_temp().await.expect("clears"), 2);
    assert_eq!(names(&tmp), Vec::<String>::new());
}

/// A sealed download knows its hash before it has its name, and is placed
/// by it after.
#[tokio::test]
async fn a_sealed_download_has_its_hash_before_it_is_placed() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let mut incoming = cache.incoming(None).await.expect("starts");
    incoming.write(b"hello world").await.expect("writes");
    let sealed = incoming.seal().await.expect("seals");
    assert_eq!((sealed.hash(), sealed.bytes()), (&hash(HELLO), 11));
    assert_eq!(names(&dir.0.join("media").join("b9")), Vec::<String>::new());
    let stored = sealed.place().await.expect("places");
    assert_eq!(
        (stored.hash, stored.bytes, stored.new),
        (hash(HELLO), 11, true)
    );
    assert_eq!(std::fs::read(&stored.path).expect("reads"), b"hello world");
    assert_eq!(
        names(&dir.0.join("media").join("tmp")),
        Vec::<String>::new()
    );
}

/// A sealed download that is dropped, as when its task is cancelled, leaves
/// no temp file.
#[tokio::test]
async fn a_dropped_sealed_download_leaves_no_temp_file() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let mut incoming = cache.incoming(None).await.expect("starts");
    incoming.write(b"hello world").await.expect("writes");
    let sealed = incoming.seal().await.expect("seals");
    let tmp = dir.0.join("media").join("tmp");
    assert_eq!(names(&tmp).len(), 1);
    drop(sealed);
    tokio::time::timeout(Duration::from_secs(10), async {
        while !names(&tmp).is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the temp file goes");
}

/// Each temp path is new and in the temp folder, which `clear_temp` clears.
#[tokio::test]
async fn each_temp_path_is_new() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let one = cache.temp_path().await.expect("a path");
    let two = cache.temp_path().await.expect("a path");
    assert_ne!(one, two);
    let tmp = dir.0.join("media").join("tmp");
    for path in [&one, &two] {
        assert_eq!(path.parent(), Some(tmp.as_path()));
        assert!(!path.exists());
    }
    assert!(tmp.is_dir());
}

/// A variant is placed once: a second one made at the same time is dropped,
/// and the first stays whole.
#[tokio::test]
async fn a_variant_is_placed_once() {
    let dir = TempDir::new();
    let cache = MediaCache::new(&dir.0);
    let hash = hash(HELLO);
    let first = cache.temp_path().await.expect("a path");
    std::fs::write(&first, b"first").expect("writes");
    let second = cache.temp_path().await.expect("a path");
    std::fs::write(&second, b"second").expect("writes");
    assert!(
        cache
            .place_variant(&first, &hash, Variant::Thumb)
            .await
            .expect("places")
    );
    assert!(
        !cache
            .place_variant(&second, &hash, Variant::Thumb)
            .await
            .expect("there already")
    );
    let thumb = cache.variant_path(&hash, Variant::Thumb);
    assert_eq!(std::fs::read(&thumb).expect("reads"), b"first");
    assert_eq!(
        names(&dir.0.join("media").join("tmp")),
        Vec::<String>::new()
    );
}
