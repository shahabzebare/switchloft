//! Request rate limiting: one token bucket per session plus one for server
//! calls. Callers wait for their turn; they are never rejected (spec M1-03, R8).

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use crate::Scope;

/// A token bucket's rate and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    /// Requests per second, on average (default 5).
    pub per_second: NonZeroU32,
    /// How many requests may go at once after an idle spell (default 10).
    pub burst: NonZeroU32,
}

impl RateLimit {
    /// A rate of `per_second` requests per second with bursts of `burst`.
    pub const fn new(per_second: NonZeroU32, burst: NonZeroU32) -> Self {
        Self { per_second, burst }
    }
}

impl Default for RateLimit {
    fn default() -> Self {
        Self::new(NonZeroU32::MIN, NonZeroU32::MIN)
    }
}

/// One bucket.
pub(crate) struct TokenBucket {
    #[cfg(test)]
    grants: std::sync::atomic::AtomicUsize,
}

impl TokenBucket {
    pub(crate) fn new(_limit: RateLimit) -> Self {
        Self {
            #[cfg(test)]
            grants: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Waits until this bucket lets one request go.
    pub(crate) async fn acquire(&self) {}

    #[cfg(test)]
    pub(crate) fn grants(&self) -> usize {
        self.grants.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The buckets of one client: one for server calls, one per session.
pub(crate) struct Limiters {
    server: TokenBucket,
    session_rate: RateLimit,
    sessions: Mutex<HashMap<String, Arc<TokenBucket>>>,
}

impl Limiters {
    pub(crate) fn new(server_rate: RateLimit, session_rate: RateLimit) -> Self {
        Self {
            server: TokenBucket::new(server_rate),
            session_rate,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Waits until the bucket for `scope` lets one request go.
    pub(crate) async fn acquire(&self, _scope: &Scope) {}

    /// How many requests the bucket for `scope` has let through.
    #[cfg(test)]
    pub(crate) fn grants(&self, scope: &Scope) -> usize {
        match scope {
            Scope::Server => self.server.grants(),
            Scope::Session(name) => self
                .sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(name)
                .map_or(0, |bucket| bucket.grants()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::task::JoinSet;
    use tokio::time::Instant;

    fn rate(per_second: u32, burst: u32) -> RateLimit {
        RateLimit::new(
            NonZeroU32::new(per_second).expect("test rate is non-zero"),
            NonZeroU32::new(burst).expect("test burst is non-zero"),
        )
    }

    fn millis_since(start: Instant) -> u128 {
        (Instant::now() - start).as_millis()
    }

    #[test]
    fn default_rate_is_five_per_second_with_bursts_of_ten() {
        assert_eq!(RateLimit::default(), rate(5, 10));
    }

    /// AC5: 15 requests at 5/s with a bucket of 10: ten go at once, then one
    /// every 200 ms.
    #[tokio::test(start_paused = true)]
    async fn burst_beyond_the_bucket_is_spread_at_the_configured_rate() {
        let bucket = TokenBucket::new(RateLimit::default());
        let start = Instant::now();
        let mut times = Vec::new();
        for _ in 0..15 {
            bucket.acquire().await;
            times.push(millis_since(start));
        }
        assert_eq!(
            times,
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 200, 400, 600, 800, 1_000]
        );
        assert_eq!(bucket.grants(), 15);
    }

    /// AC5: callers that arrive together all get through, in turn, and none
    /// is turned away.
    #[tokio::test(start_paused = true)]
    async fn concurrent_callers_all_complete_and_none_is_rejected() {
        let bucket = Arc::new(TokenBucket::new(RateLimit::default()));
        let start = Instant::now();
        let mut tasks = JoinSet::new();
        for _ in 0..25 {
            let bucket = Arc::clone(&bucket);
            tasks.spawn(async move {
                bucket.acquire().await;
                millis_since(start)
            });
        }
        let mut times = tasks.join_all().await;
        times.sort_unstable();
        let mut expected = vec![0; 10];
        expected.extend((1..=15).map(|k| k * 200));
        assert_eq!(times, expected);
        assert_eq!(bucket.grants(), 25);
    }

    #[tokio::test(start_paused = true)]
    async fn other_rates_space_requests_by_one_over_the_rate() {
        let bucket = TokenBucket::new(rate(2, 1));
        let start = Instant::now();
        let mut times = Vec::new();
        for _ in 0..4 {
            bucket.acquire().await;
            times.push(millis_since(start));
        }
        assert_eq!(times, [0, 500, 1_000, 1_500]);
    }

    #[tokio::test(start_paused = true)]
    async fn bucket_refills_after_idle() {
        let bucket = TokenBucket::new(RateLimit::default());
        for _ in 0..10 {
            bucket.acquire().await;
        }
        tokio::time::advance(Duration::from_secs(2)).await;
        let start = Instant::now();
        for _ in 0..10 {
            bucket.acquire().await;
        }
        assert_eq!(millis_since(start), 0, "a full bucket after 2 s idle");
        bucket.acquire().await;
        assert_eq!(millis_since(start), 200);
    }

    #[tokio::test(start_paused = true)]
    async fn session_buckets_and_the_server_bucket_are_independent() {
        let limiters = Limiters::new(rate(1, 1), rate(1, 1));
        let a = Scope::Session("a".to_owned());
        let b = Scope::Session("b".to_owned());
        let start = Instant::now();
        limiters.acquire(&Scope::Server).await;
        limiters.acquire(&a).await;
        limiters.acquire(&b).await;
        assert_eq!(millis_since(start), 0, "each bucket has its own token");
        limiters.acquire(&a).await;
        assert_eq!(millis_since(start), 1_000, "session a waits for its own refill");
        limiters.acquire(&Scope::Server).await;
        limiters.acquire(&b).await;
        assert_eq!(millis_since(start), 1_000, "the others refilled meanwhile");
        assert_eq!(limiters.grants(&Scope::Server), 2);
        assert_eq!(limiters.grants(&a), 2);
        assert_eq!(limiters.grants(&b), 2);
        assert_eq!(limiters.grants(&Scope::Session("c".to_owned())), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn session_rate_and_server_rate_are_configured_separately() {
        let limiters = Limiters::new(rate(1, 1), rate(4, 1));
        let session = Scope::Session("default".to_owned());
        let start = Instant::now();
        limiters.acquire(&session).await;
        limiters.acquire(&session).await;
        assert_eq!(millis_since(start), 250);
        limiters.acquire(&Scope::Server).await;
        assert_eq!(millis_since(start), 250, "the server bucket is still full");
        limiters.acquire(&Scope::Server).await;
        assert_eq!(millis_since(start), 1_250);
    }
}
