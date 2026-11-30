//! The foreign origin (spec M3-02, R3): a second server on another port that
//! stands in for S3 presigned URLs and WhatsApp's picture CDN. It records
//! whether any request carried an API key, so tests can prove a client never
//! sends the key to a host other than its WAHA server.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A running foreign origin. Clones share the same server and counters. It
/// stops when its mock stops.
#[derive(Debug, Clone)]
pub struct ForeignOrigin {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    base_url: String,
    requests: AtomicUsize,
    saw_api_key: AtomicBool,
}

impl ForeignOrigin {
    /// Its base URL, for example `http://127.0.0.1:52345`.
    pub fn base_url(&self) -> &str {
        &self.inner.base_url
    }

    /// How many requests it has received, of any kind.
    pub fn request_count(&self) -> usize {
        self.inner.requests.load(Ordering::SeqCst)
    }

    /// Whether any request carried an `X-Api-Key` header or an `x-api-key`
    /// query param (any case), whatever the value.
    pub fn saw_api_key(&self) -> bool {
        self.inner.saw_api_key.load(Ordering::SeqCst)
    }
}
