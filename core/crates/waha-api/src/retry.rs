//! Retries for `GET` only, with exponential backoff and jitter (spec M1-03, R7).

use std::future::Future;
use std::time::Duration;

use backon::{ExponentialBuilder, Retryable};
use reqwest::Method;

use crate::ApiError;

/// How a failed `GET` is retried. `POST`, `PUT`, `PATCH` and `DELETE` are
/// never retried by this client, and neither are the `GET`s of
/// [`WahaClient::timelock`](crate::WahaClient::timelock) and
/// [`WahaClient::capping`](crate::WahaClient::capping).
///
/// Delays grow by a factor of 2 from `min_delay`, each with up to 100% random
/// jitter added: with the defaults, about 0.5–1 s, 1–2 s, then 2–4 s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt (default 3). 0 turns retries off.
    pub max_retries: usize,
    /// The first delay, before jitter (default 500 ms).
    pub min_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            min_delay: Duration::from_millis(500),
        }
    }
}

impl RetryPolicy {
    /// The backon backoff for this policy.
    pub(crate) fn backoff(&self) -> ExponentialBuilder {
        ExponentialBuilder::new()
            .with_min_delay(self.min_delay)
            .with_factor(2.0)
            .with_max_times(self.max_retries)
            // Adds a random 0–100% of each delay.
            .with_jitter()
    }
}

/// Runs `op` once, or for a `GET`, retries it on a retryable [`ApiError`]
/// as `policy` says.
pub(crate) async fn run<T, F, Fut>(
    policy: &RetryPolicy,
    method: &Method,
    mut op: F,
) -> Result<T, ApiError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, ApiError>>,
{
    if *method != Method::GET || policy.max_retries == 0 {
        return op().await;
    }
    op.retry(policy.backoff())
        .when(ApiError::is_retryable)
        .notify(|err, delay| {
            // `ApiError`'s Debug never holds the server's message.
            tracing::debug!(error = ?err, ?delay, "retrying a WAHA GET");
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NetworkKind;
    use backon::BackoffBuilder;
    use std::cell::RefCell;
    use tokio::time::Instant;

    fn server_error() -> ApiError {
        ApiError::Server {
            status: 503,
            message: None,
            trace_id: None,
        }
    }

    #[test]
    fn only_network_server_and_rate_limited_are_retryable() {
        let message = || None;
        let trace_id = || None;
        let retryable = [
            ApiError::Network {
                kind: NetworkKind::Connect,
                trace_id: None,
            },
            ApiError::Network {
                kind: NetworkKind::Timeout,
                trace_id: None,
            },
            server_error(),
            ApiError::RateLimited {
                message: message(),
                trace_id: trace_id(),
            },
        ];
        for err in &retryable {
            assert!(err.is_retryable(), "{err:?}");
        }
        let final_errors = [
            ApiError::Unauthorized {
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::Forbidden {
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::NotFound {
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::Unsupported {
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::ReachoutTimelock {
                status: 500,
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::MessageCapped {
                status: 475,
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::Rejected {
                status: 400,
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::Decode {
                status: 200,
                message: message(),
                trace_id: trace_id(),
            },
            ApiError::InvalidRequest { reason: "test" },
        ];
        for err in &final_errors {
            assert!(!err.is_retryable(), "{err:?}");
        }
    }

    #[test]
    fn default_policy_is_three_retries_from_500ms() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.max_retries, 3);
        assert_eq!(policy.min_delay, Duration::from_millis(500));
    }

    #[test]
    fn default_backoff_is_three_exponential_delays_from_500ms_with_jitter() {
        let ranges = [(500, 1_000), (1_000, 2_000), (2_000, 4_000)];
        let mut above_base = false;
        for _ in 0..20 {
            let delays: Vec<Duration> = RetryPolicy::default().backoff().build().collect();
            assert_eq!(delays.len(), 3, "{delays:?}");
            for (delay, (low, high)) in delays.iter().zip(ranges) {
                let ms = delay.as_millis();
                assert!(ms >= low && ms < high, "{delays:?}");
                above_base |= ms > low;
            }
        }
        assert!(above_base, "jitter never added anything");
        let none = RetryPolicy {
            max_retries: 0,
            min_delay: Duration::from_millis(500),
        };
        assert_eq!(none.backoff().build().count(), 0);
    }

    /// The delays are really waited, on a paused clock, through `run` itself.
    #[tokio::test(start_paused = true)]
    async fn get_retries_wait_exponential_jittered_delays() {
        let ranges = [(500, 1_000), (1_000, 2_000), (2_000, 4_000)];
        let mut above_base = false;
        for _ in 0..10 {
            let attempts = RefCell::new(Vec::new());
            let result: Result<(), ApiError> = run(&RetryPolicy::default(), &Method::GET, || {
                attempts.borrow_mut().push(Instant::now());
                async { Err(server_error()) }
            })
            .await;
            assert!(matches!(result, Err(ApiError::Server { status: 503, .. })));
            let attempts = attempts.into_inner();
            assert_eq!(attempts.len(), 4, "one call plus three retries");
            for (pair, (low, high)) in attempts.windows(2).zip(ranges) {
                let gap = (pair[1] - pair[0]).as_millis();
                // tokio's timer rounds a deadline up to the next whole
                // millisecond, so a 999.9 ms delay fires at 1000 ms.
                assert!(
                    gap >= low && gap <= high,
                    "gap {gap} ms not in [{low}, {high}]"
                );
                above_base |= gap > low;
            }
        }
        assert!(above_base, "jitter never added anything");
    }

    #[tokio::test(start_paused = true)]
    async fn non_get_methods_run_once() {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            let calls = RefCell::new(0);
            let result: Result<(), ApiError> = run(&RetryPolicy::default(), &method, || {
                *calls.borrow_mut() += 1;
                async { Err(server_error()) }
            })
            .await;
            assert!(result.is_err());
            assert_eq!(calls.into_inner(), 1, "{method}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn get_stops_at_a_final_error_and_returns_success() {
        let calls = RefCell::new(0);
        let result: Result<(), ApiError> = run(&RetryPolicy::default(), &Method::GET, || {
            *calls.borrow_mut() += 1;
            async {
                Err(ApiError::NotFound {
                    message: None,
                    trace_id: None,
                })
            }
        })
        .await;
        assert!(matches!(result, Err(ApiError::NotFound { .. })));
        assert_eq!(calls.into_inner(), 1);

        let calls = RefCell::new(0);
        let result = run(&RetryPolicy::default(), &Method::GET, || {
            *calls.borrow_mut() += 1;
            let n = *calls.borrow();
            async move { if n < 3 { Err(server_error()) } else { Ok(n) } }
        })
        .await;
        assert_eq!(result.ok(), Some(3));
    }
}
