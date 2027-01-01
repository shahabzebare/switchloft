//! What a failed try of a send means, and when the next one goes (spec
//! M4-01, R5 to R8, R12). Pure: no store, no clock, no network.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::time::Duration;

use waha_api::ApiError;

use super::Restriction;
use crate::sync::RemoteError;

/// How many times a send that failed with a server error or 429 goes again
/// before it fails for good (R6).
pub(crate) const MAX_RETRIES: u32 = 3;

/// The first pause before a send goes again (R5).
pub(crate) const FIRST_BACKOFF: Duration = Duration::from_secs(1);

/// The longest pause before a send goes again (R5).
pub(crate) const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// What a failed try means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No whole answer came, or the server isn't connected: the send waits
    /// and goes again, and the try doesn't count (R5).
    Network,
    /// A server error or 429: it counts, and the send goes again up to
    /// [`MAX_RETRIES`] times (R6).
    Retryable,
    /// WhatsApp's timelock (463) or message capping (475): the send fails at
    /// once, and nothing sends it again by itself (R7). Comes before the
    /// server error rule: a timelock that comes as a 500 is never retried
    /// (design notes, 463 and 475; `waha-api` reads the status and the body's
    /// text).
    Restricted(Restriction),
    /// 404 or 501: the send fails at once, and the capability it used is
    /// downgraded (R8).
    Unsupported,
    /// Any other refusal: the send fails at once (R8).
    Rejected,
    /// A 2xx whose body doesn't fit: WAHA took the send, without an id that
    /// this build can read.
    Accepted,
}

impl Failure {
    /// What `error` means for a send.
    pub(crate) fn of(error: &RemoteError) -> Self {
        let RemoteError::Api(error) = error else {
            // Not connected, or the app is shutting down.
            return Failure::Network;
        };
        match error {
            ApiError::Network { .. } => Failure::Network,
            ApiError::ReachoutTimelock { .. } => Failure::Restricted(Restriction::ReachoutTimelock),
            ApiError::MessageCapped { .. } => Failure::Restricted(Restriction::MessageCapping),
            ApiError::Server { .. } | ApiError::RateLimited { .. } => Failure::Retryable,
            ApiError::NotFound { .. } | ApiError::Unsupported { .. } => Failure::Unsupported,
            ApiError::Decode { .. } => Failure::Accepted,
            ApiError::Unauthorized { .. }
            | ApiError::Forbidden { .. }
            | ApiError::Rejected { .. }
            | ApiError::InvalidRequest { .. } => Failure::Rejected,
        }
    }
}

/// What happens to a send after a failed try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// It goes again once the pause is over: `tries` is what the pause was
    /// worked out from.
    Retry {
        /// How many tries in a row failed this way.
        tries: u32,
    },
    /// It failed for good.
    Fail,
    /// WAHA took it after all.
    Sent,
}

/// What happens after a try that failed with `failure`: the attempts that
/// count now, and what comes next. `attempts` is what counted before,
/// `network_tries` how many network errors in a row came before this one.
pub(crate) fn after(failure: Failure, attempts: u32, network_tries: u32) -> (u32, Next) {
    match failure {
        Failure::Network => (
            attempts,
            Next::Retry {
                tries: network_tries.saturating_add(1),
            },
        ),
        Failure::Retryable => {
            let attempts = attempts.saturating_add(1);
            if attempts > MAX_RETRIES {
                (attempts, Next::Fail)
            } else {
                (attempts, Next::Retry { tries: attempts })
            }
        }
        Failure::Restricted(_) | Failure::Unsupported | Failure::Rejected => {
            (attempts.saturating_add(1), Next::Fail)
        }
        Failure::Accepted => (attempts, Next::Sent),
    }
}

/// The pause before try `tries + 1` (R5): 1 s, doubling with each try, up
/// to 30 s, with jitter. `jitter` is from 0 to 1: the pause is between half
/// of that and all of it, and never under 1 s.
pub(crate) fn backoff(tries: u32, jitter: f64) -> Duration {
    let doublings = tries.saturating_sub(1).min(31);
    let full = FIRST_BACKOFF
        .saturating_mul(1u32 << doublings)
        .min(MAX_BACKOFF);
    let share = 0.5 + 0.5 * jitter.clamp(0.0, 1.0);
    full.mul_f64(share).clamp(FIRST_BACKOFF, MAX_BACKOFF)
}

/// A random number from 0 to 1 for [`backoff`]'s jitter. The standard
/// library's hasher keys are random, which is all jitter needs.
pub(crate) fn jitter() -> f64 {
    let bits = RandomState::new().hash_one(0_u8);
    // 53 bits: as many as an f64 holds exactly.
    let top = bits >> 11;
    top as f64 / (1u64 << 53) as f64
}

/// What goes in `last_error` (R12): the kind of error, its status and the
/// trace id of its `traceparent`. Never the server's message, which can
/// repeat the body, nor the key.
pub(crate) fn last_error(error: &RemoteError) -> String {
    let RemoteError::Api(error) = error else {
        return "kind=not_connected".to_owned();
    };
    let kind = match error {
        ApiError::Unauthorized { .. } => "unauthorized",
        ApiError::Forbidden { .. } => "forbidden",
        ApiError::NotFound { .. } => "not_found",
        ApiError::Unsupported { .. } => "unsupported",
        ApiError::ReachoutTimelock { .. } => "reachout_timelock",
        ApiError::MessageCapped { .. } => "message_capped",
        ApiError::RateLimited { .. } => "rate_limited",
        ApiError::Rejected { .. } => "rejected",
        ApiError::Server { .. } => "server",
        ApiError::Network { .. } => "network",
        ApiError::Decode { .. } => "decode",
        ApiError::InvalidRequest { .. } => "invalid_request",
    };
    let mut text = format!("kind={kind}");
    if let ApiError::Network {
        kind: network_kind, ..
    } = error
    {
        text.push_str(&format!(" network={network_kind:?}"));
    }
    if let Some(status) = error.status() {
        text.push_str(&format!(" status={status}"));
    }
    if let Some(trace_id) = error.trace_id() {
        text.push_str(&format!(" traceparent={trace_id}"));
    }
    text
}

/// Whether a send's `last_error` says that WAHA refused it for good, so it
/// never went out: a 4xx, a 501 or a restriction. After a server error, a
/// network error or an interrupted run it may have.
pub(crate) fn refused(last_error: Option<&str>) -> bool {
    const REFUSALS: [&str; 8] = [
        "unauthorized",
        "forbidden",
        "not_found",
        "unsupported",
        "reachout_timelock",
        "message_capped",
        "rejected",
        "invalid_request",
    ];
    let kind = last_error
        .and_then(|text| text.strip_prefix("kind="))
        .and_then(|rest| rest.split([' ', ':']).next());
    kind.is_some_and(|kind| REFUSALS.contains(&kind))
}

/// What `last_error` says of a send that was on its way when the app
/// stopped, and may have gone out (R11).
pub(crate) const MAY_HAVE_BEEN_SENT: &str = "kind=interrupted: may have been sent";

#[cfg(test)]
mod tests {
    use waha_api::NetworkKind;

    use super::*;

    fn api(error: ApiError) -> RemoteError {
        RemoteError::Api(error)
    }

    fn server(status: u16) -> ApiError {
        ApiError::Server {
            status,
            message: None,
            trace_id: None,
        }
    }

    /// R5 to R8: each answer to a send means one thing. A timelock or
    /// capping is a restriction whatever its status: `waha-api` reads it
    /// from a 500's text too (design notes).
    #[test]
    fn each_error_means_one_thing_for_a_send() {
        let network = ApiError::Network {
            kind: NetworkKind::Timeout,
            trace_id: None,
        };
        let timelock_in_500 = ApiError::ReachoutTimelock {
            status: 500,
            message: None,
            trace_id: None,
        };
        let capped = ApiError::MessageCapped {
            status: 475,
            message: None,
            trace_id: None,
        };
        let cases = [
            (RemoteError::NotConnected, Failure::Network),
            (api(network), Failure::Network),
            (
                api(timelock_in_500),
                Failure::Restricted(Restriction::ReachoutTimelock),
            ),
            (
                api(capped),
                Failure::Restricted(Restriction::MessageCapping),
            ),
            (api(server(500)), Failure::Retryable),
            (api(server(503)), Failure::Retryable),
            (
                api(ApiError::RateLimited {
                    message: None,
                    trace_id: None,
                }),
                Failure::Retryable,
            ),
            (
                api(ApiError::NotFound {
                    message: None,
                    trace_id: None,
                }),
                Failure::Unsupported,
            ),
            (
                api(ApiError::Unsupported {
                    message: None,
                    trace_id: None,
                }),
                Failure::Unsupported,
            ),
            (
                api(ApiError::Rejected {
                    status: 400,
                    message: None,
                    trace_id: None,
                }),
                Failure::Rejected,
            ),
            (
                api(ApiError::Forbidden {
                    message: None,
                    trace_id: None,
                }),
                Failure::Rejected,
            ),
            (
                api(ApiError::Decode {
                    status: 201,
                    message: None,
                    trace_id: None,
                }),
                Failure::Accepted,
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(Failure::of(&error), expected, "{error:?}");
        }
    }

    /// R6: 500 four times is three retries, then Failed with four attempts.
    /// R5: a network error never counts. R7, R8: the rest fail at once.
    #[test]
    fn retries_stop_after_three_and_network_errors_never_count() {
        let mut attempts = 0;
        let mut seen = Vec::new();
        for _ in 0..4 {
            let (counted, next) = after(Failure::Retryable, attempts, 0);
            attempts = counted;
            seen.push(next);
        }
        assert_eq!(
            seen,
            [
                Next::Retry { tries: 1 },
                Next::Retry { tries: 2 },
                Next::Retry { tries: 3 },
                Next::Fail
            ]
        );
        assert_eq!(attempts, 4);
        assert_eq!(
            after(Failure::Network, 2, 40),
            (2, Next::Retry { tries: 41 })
        );
        for failure in [
            Failure::Restricted(Restriction::ReachoutTimelock),
            Failure::Restricted(Restriction::MessageCapping),
            Failure::Unsupported,
            Failure::Rejected,
        ] {
            assert_eq!(after(failure, 0, 0), (1, Next::Fail), "{failure:?}");
        }
        assert_eq!(after(Failure::Accepted, 1, 0), (1, Next::Sent));
    }

    /// R5: 1 s to 30 s, doubling, with jitter that never leaves that range.
    #[test]
    fn the_backoff_doubles_from_one_to_thirty_seconds_with_jitter() {
        let seconds = |tries, jitter| backoff(tries, jitter).as_secs_f64();
        assert_eq!(seconds(1, 1.0), 1.0);
        assert_eq!(seconds(2, 1.0), 2.0);
        assert_eq!(seconds(3, 1.0), 4.0);
        assert_eq!(seconds(5, 1.0), 16.0);
        assert_eq!(seconds(6, 1.0), 30.0);
        assert_eq!(seconds(u32::MAX, 1.0), 30.0);
        assert_eq!(seconds(3, 0.0), 2.0, "half of 4 s");
        assert_eq!(seconds(1, 0.0), 1.0, "never under 1 s");
        for tries in 0..40 {
            for _ in 0..20 {
                let pause = backoff(tries, jitter());
                assert!(
                    (FIRST_BACKOFF..=MAX_BACKOFF).contains(&pause),
                    "{tries}: {pause:?}"
                );
            }
        }
        let jitters: Vec<f64> = (0..100).map(|_| jitter()).collect();
        assert!(jitters.iter().all(|jitter| (0.0..1.0).contains(jitter)));
        assert!(
            jitters.windows(2).any(|pair| pair[0] != pair[1]),
            "the jitter varies"
        );
    }

    /// Review M6: only a refusal for good says that a send never went out.
    #[test]
    fn a_refusal_for_good_is_told_from_a_failure_that_may_have_gone() {
        for text in [
            "kind=rejected status=400",
            "kind=reachout_timelock status=500",
            "kind=message_capped status=475",
            "kind=unsupported status=501",
            "kind=not_found status=404",
        ] {
            assert!(refused(Some(text)), "{text}");
        }
        for text in [
            "kind=server status=500",
            "kind=rate_limited status=429",
            "kind=network network=Timeout",
            "kind=decode status=201",
            MAY_HAVE_BEEN_SENT,
        ] {
            assert!(!refused(Some(text)), "{text}");
        }
        assert!(!refused(None));
    }

    /// R12: the kind, the status and the trace id; never the server's
    /// message, which repeats the body, or a key it held.
    #[test]
    fn last_error_holds_the_kind_status_and_trace_id_only() {
        let error = api(ApiError::Server {
            status: 502,
            message: Some("bad gateway for x-api-key=SECRET-KEY and Hi Sara".to_owned()),
            trace_id: Some("0af7651916cd43dd8448eb211c80319c".to_owned()),
        });
        let text = last_error(&error);
        assert_eq!(
            text,
            "kind=server status=502 traceparent=0af7651916cd43dd8448eb211c80319c"
        );
        let network = api(ApiError::Network {
            kind: NetworkKind::Connect,
            trace_id: None,
        });
        assert_eq!(last_error(&network), "kind=network network=Connect");
        assert_eq!(last_error(&RemoteError::NotConnected), "kind=not_connected");
    }
}
