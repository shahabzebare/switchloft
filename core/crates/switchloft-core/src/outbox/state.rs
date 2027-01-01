//! What a failed try of a send means, and when the next one goes (spec
//! M4-01, R5 to R8, R12). Pure: no store, no clock, no network.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::time::Duration;

use waha_api::{ApiError, NetworkKind};

use super::Restriction;
use crate::sync::RemoteError;

/// How many times a send that failed with a server error or 429 goes again
/// before it fails for good (R6).
pub(crate) const MAX_RETRIES: u32 = 3;

/// The first pause before a send goes again (R5).
pub(crate) const FIRST_BACKOFF: Duration = Duration::from_secs(1);

/// The longest pause before a send goes again (R5).
pub(crate) const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// How long a send in doubt waits for its echo before anything else
/// (review 2, H1; review 3, M-2): then it is looked up, where it can be,
/// or fails as "may have been sent". The echo of a delivered message comes
/// within seconds, and WAHA has the message only once it went, which can
/// be after the client gave up; a minute leaves room for both.
pub(crate) const GRACE: Duration = Duration::from_secs(60);

/// How long, after the grace, a send in doubt that can be looked up is
/// looked up again when a lookup fails, before it fails as "may have been
/// sent" (review 3, M-1).
pub(crate) const LOOKUPS: Duration = Duration::from_secs(120);

/// What a failed try means. `sendText` is no idempotent request: a try that
/// may have reached WhatsApp never goes again blindly (review 2, H1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Nothing reached WAHA: the server isn't connected, or the connection
    /// failed before the request went (connect, DNS, TLS). The send waits
    /// and goes again, and the try doesn't count (R5).
    NotSent,
    /// 429: WAHA refused it for now. It counts, and the send goes again up
    /// to [`MAX_RETRIES`] times (R6).
    RateLimited,
    /// It may have reached WhatsApp: the request timed out, the connection
    /// broke after it went, or a server error (5xx but 501). It counts. A
    /// send with a pre-generated id is looked up before it goes again (R6);
    /// one without waits for its echo, then fails as "may have been sent".
    MaybeSent,
    /// WhatsApp's timelock (463) or message capping (475): the send fails at
    /// once, and nothing sends it again by itself (R7). Comes before the
    /// server error rule: a timelock that comes as a 500 is never retried
    /// (design notes, 463 and 475; `waha-api` reads the status and the body's
    /// text).
    Restricted(Restriction),
    /// 404 or 501: the send fails at once (R8).
    Unsupported,
    /// Any other refusal: the send fails at once (R8).
    Rejected,
    /// A 2xx whose body doesn't fit: WAHA took the send, without an id that
    /// this build can read. To a lookup it says nothing: it may be an empty
    /// answer (review 5, L-2).
    Accepted,
}

impl Failure {
    /// What `error` means for a send.
    pub(crate) fn of(error: &RemoteError) -> Self {
        let error = match error {
            // Not connected, or the app is shutting down: nothing went.
            RemoteError::NotConnected => return Failure::NotSent,
            RemoteError::Api(error) => error,
        };
        match error {
            ApiError::Network { kind, .. } => match kind {
                // The request never left this computer: `waha-api` says TLS
                // only for a connect that failed (review 3, H-1).
                NetworkKind::Connect | NetworkKind::Dns | NetworkKind::Tls => Failure::NotSent,
                // It went, and no whole answer came.
                NetworkKind::Timeout | NetworkKind::Other => Failure::MaybeSent,
            },
            ApiError::ReachoutTimelock { .. } => Failure::Restricted(Restriction::ReachoutTimelock),
            ApiError::MessageCapped { .. } => Failure::Restricted(Restriction::MessageCapping),
            ApiError::RateLimited { .. } => Failure::RateLimited,
            ApiError::Server { .. } => Failure::MaybeSent,
            ApiError::NotFound { .. } | ApiError::Unsupported { .. } => Failure::Unsupported,
            ApiError::Decode { .. } => Failure::Accepted,
            ApiError::Unauthorized { .. }
            | ApiError::Forbidden { .. }
            | ApiError::Rejected { .. }
            | ApiError::InvalidRequest { .. } => Failure::Rejected,
        }
    }
}

/// What a failed `new-message-id` means for the send that asked (review 4,
/// L-B). The send goes without an id only when the server has none, or
/// refuses the request for good: a send without one could never go again
/// safely. Nothing here counts in the send's attempts: it was never POSTed
/// (review 5, L-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdAnswer {
    /// No answer came (the network, or no connection): the send waits, and
    /// asks again (R5). It doesn't count: a `GET` changes nothing.
    NotNow,
    /// A server error, 429, an answer that doesn't decode, or a 4xx that
    /// says "not now": 408, 409, 422 (the session isn't running, or a
    /// precondition failed: research apps-integrations-releases §8.2) and
    /// 425. The send waits and asks again, up to [`MAX_RETRIES`] retries, as
    /// after a 429 (R6; review 6).
    Trouble,
    /// 404 (no such route) or 501: the server has no pre-generated ids. The
    /// registry learns it, as `Caps::learn` allows for these two only, and
    /// the send goes without one.
    NoIds,
    /// Another 4xx than 401, 403, 429, 463, 475 and the "not now" ones: this
    /// send goes without an id, and nothing is learned (review 6). No status
    /// is documented for an engine without ids (`NotImplementedByEngineError`,
    /// "presumably a 501/4xx"; spec, open questions), and a 4xx doesn't say
    /// that the route is missing: the next send asks again.
    Without,
    /// 401, 403, a restriction, or a request that couldn't be built or
    /// followed: the send fails, never sent.
    Refused(Failure),
}

impl IdAnswer {
    /// What `error` from `new-message-id` means.
    pub(crate) fn of(error: &RemoteError) -> Self {
        let error = match error {
            RemoteError::NotConnected => return IdAnswer::NotNow,
            RemoteError::Api(error) => error,
        };
        match error {
            ApiError::Network { .. } => IdAnswer::NotNow,
            ApiError::Server { .. } | ApiError::RateLimited { .. } | ApiError::Decode { .. } => {
                IdAnswer::Trouble
            }
            ApiError::Rejected {
                status: 408 | 409 | 422 | 425,
                ..
            } => IdAnswer::Trouble,
            ApiError::NotFound { .. } | ApiError::Unsupported { .. } => IdAnswer::NoIds,
            ApiError::Rejected { status, .. } if (400..500).contains(status) => IdAnswer::Without,
            ApiError::ReachoutTimelock { .. } => {
                IdAnswer::Refused(Failure::Restricted(Restriction::ReachoutTimelock))
            }
            ApiError::MessageCapped { .. } => {
                IdAnswer::Refused(Failure::Restricted(Restriction::MessageCapping))
            }
            ApiError::Unauthorized { .. }
            | ApiError::Forbidden { .. }
            | ApiError::Rejected { .. }
            | ApiError::InvalidRequest { .. } => IdAnswer::Refused(Failure::Rejected),
        }
    }
}

/// What `last_error` adds for a failure of `new-message-id`: the send was
/// never POSTed, so no echo is taken for it ([`refused`]).
pub(crate) const AT_ID: &str = " stage=id";

/// What happens to a send after a failed try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// It goes again once the pause is over: `tries` is what the pause was
    /// worked out from.
    Retry {
        /// How many tries in a row failed this way.
        tries: u32,
    },
    /// It may have gone out: it stays `SENDING`, waits the grace for its
    /// echo, then is looked up or fails as "may have been sent".
    Doubt,
    /// It failed for good.
    Fail,
    /// WAHA took it after all.
    Sent,
}

/// What happens after a try that failed with `failure`: what counts now,
/// and what comes next. `attempts` is what counted before: the send's
/// attempts for a POST, the troubles of its id requests for a
/// `new-message-id` (review 5, L-1). `network_tries` is how many network
/// errors in a row came before this one.
pub(crate) fn after(failure: Failure, attempts: u32, network_tries: u32) -> (u32, Next) {
    match failure {
        Failure::NotSent => (
            attempts,
            Next::Retry {
                tries: network_tries.saturating_add(1),
            },
        ),
        Failure::RateLimited => {
            let attempts = attempts.saturating_add(1);
            if attempts > MAX_RETRIES {
                (attempts, Next::Fail)
            } else {
                (attempts, Next::Retry { tries: attempts })
            }
        }
        Failure::MaybeSent => (attempts.saturating_add(1), Next::Doubt),
        Failure::Restricted(_) | Failure::Unsupported | Failure::Rejected => {
            (attempts.saturating_add(1), Next::Fail)
        }
        Failure::Accepted => (attempts, Next::Sent),
    }
}

/// How many database errors in a row a worker tries again after a pause;
/// after that it waits for the next wake-up (review 3, L-3).
pub(crate) const MAX_STORE_FAILURES: u32 = 5;

/// Whether a worker tries a step again by itself after `failures` database
/// errors in a row.
pub(crate) fn retries_store_error(failures: u32) -> bool {
    failures <= MAX_STORE_FAILURES
}

/// Whether a send that a lookup didn't find may go again: its attempts are
/// at most [`MAX_RETRIES`] (R6). They count its POSTs that may have gone
/// out and its 429s, never a failed `new-message-id` (review 5, L-1).
pub(crate) fn may_go_again(attempts: u32) -> bool {
    attempts <= MAX_RETRIES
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
    let error = match error {
        RemoteError::NotConnected => return "kind=not_connected".to_owned(),
        RemoteError::Api(error) => error,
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
/// never went out: a 4xx (429 too), a 501 or a restriction, or any failure
/// of its `new-message-id` (review 4, L-B). After a server error, a
/// network error or an interrupted run it may have.
pub(crate) fn refused(last_error: Option<&str>) -> bool {
    if last_error.is_some_and(|text| text.ends_with(AT_ID)) {
        return true;
    }
    const REFUSALS: [&str; 9] = [
        "rate_limited",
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
    /// from a 500's text too (design notes). What may have reached WhatsApp
    /// is told from what can't have (review 2, H1).
    #[test]
    fn each_error_means_one_thing_for_a_send() {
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
        let network = |kind| {
            api(ApiError::Network {
                kind,
                trace_id: None,
            })
        };
        let cases = [
            (RemoteError::NotConnected, Failure::NotSent),
            (network(NetworkKind::Connect), Failure::NotSent),
            (network(NetworkKind::Dns), Failure::NotSent),
            (network(NetworkKind::Tls), Failure::NotSent),
            (network(NetworkKind::Timeout), Failure::MaybeSent),
            (network(NetworkKind::Other), Failure::MaybeSent),
            (
                api(timelock_in_500),
                Failure::Restricted(Restriction::ReachoutTimelock),
            ),
            (
                api(capped),
                Failure::Restricted(Restriction::MessageCapping),
            ),
            (api(server(500)), Failure::MaybeSent),
            (api(server(504)), Failure::MaybeSent),
            (
                api(ApiError::RateLimited {
                    message: None,
                    trace_id: None,
                }),
                Failure::RateLimited,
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

    /// R6: 429 four times is three retries, then Failed with four attempts.
    /// A try that may have gone out counts, and is in doubt, not retried
    /// (review 2, H1); it may go again after a lookup while it is at most
    /// the third retry. R5: nothing that didn't go counts. R7, R8: the rest
    /// fail at once.
    #[test]
    fn retries_stop_after_three_and_a_try_that_may_have_gone_is_in_doubt() {
        let mut attempts = 0;
        let mut seen = Vec::new();
        for _ in 0..4 {
            let (counted, next) = after(Failure::RateLimited, attempts, 0);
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
        assert_eq!(after(Failure::MaybeSent, 0, 0), (1, Next::Doubt));
        assert_eq!(after(Failure::MaybeSent, 3, 0), (4, Next::Doubt));
        assert!(may_go_again(3));
        assert!(!may_go_again(4));
        assert_eq!(
            after(Failure::NotSent, 2, 40),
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

    /// Review 4, L-B: a send goes without an id only when the server has
    /// none (404, 501, learned) or for another 4xx (this send only); trouble
    /// is asked again, and a refusal fails the send. Review 6: 408, 409, 422
    /// and 425 say "not now", and are asked again.
    #[test]
    fn a_failed_id_request_means_one_thing_for_the_send() {
        let rejected = |status| {
            api(ApiError::Rejected {
                status,
                message: None,
                trace_id: None,
            })
        };
        let cases = [
            (rejected(400), IdAnswer::Without),
            (rejected(405), IdAnswer::Without),
            (rejected(408), IdAnswer::Trouble),
            (rejected(409), IdAnswer::Trouble),
            (rejected(422), IdAnswer::Trouble),
            (rejected(425), IdAnswer::Trouble),
            (rejected(302), IdAnswer::Refused(Failure::Rejected)),
            (
                api(ApiError::Unauthorized {
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::Refused(Failure::Rejected),
            ),
            (RemoteError::NotConnected, IdAnswer::NotNow),
            (
                api(ApiError::Network {
                    kind: NetworkKind::Timeout,
                    trace_id: None,
                }),
                IdAnswer::NotNow,
            ),
            (api(server(500)), IdAnswer::Trouble),
            (
                api(ApiError::RateLimited {
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::Trouble,
            ),
            (
                api(ApiError::Decode {
                    status: 200,
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::Trouble,
            ),
            (
                api(ApiError::NotFound {
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::NoIds,
            ),
            (
                api(ApiError::Unsupported {
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::NoIds,
            ),
            (
                api(ApiError::Forbidden {
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::Refused(Failure::Rejected),
            ),
            (
                api(ApiError::MessageCapped {
                    status: 475,
                    message: None,
                    trace_id: None,
                }),
                IdAnswer::Refused(Failure::Restricted(Restriction::MessageCapping)),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(IdAnswer::of(&error), expected, "{error:?}");
        }
    }

    /// Review 3, L-3: a worker tries a failed step again by itself a few
    /// times, then waits for the next wake-up.
    #[test]
    fn store_errors_are_tried_again_a_few_times() {
        assert!(retries_store_error(1));
        assert!(retries_store_error(MAX_STORE_FAILURES));
        assert!(!retries_store_error(MAX_STORE_FAILURES + 1));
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
        assert!(refused(Some("kind=rate_limited status=429")));
        assert!(refused(Some("kind=server status=500 stage=id")));
        assert!(refused(Some("kind=network network=Timeout stage=id")));
        for text in [
            "kind=server status=500",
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
