//! The add-server probe: what is asked, in which order, and what each
//! failure means (spec M1-14, R1 to R4; Plan §6.2).

use std::fmt;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};

use switchloft_sys::secrets::Secret;
use waha_api::{ApiError, ApiKey, ClientConfig, ConfigError, NetworkKind, SessionInfo, WahaClient};
use waha_types::WahaEnvironment;

use super::url::BaseUrl;
use super::{KeyScope, ServersError};

/// One step of adding a server, in the order they run (R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProbeStep {
    /// Tidy up the URL, and check that the URL and key can be used at all.
    Normalize,
    /// `GET /ping`, without the key: does WAHA answer here?
    Ping,
    /// `GET /api/server/version`: the engine, version, tier and worker.
    Version,
    /// `GET /api/sessions?all=true`: what the key reaches.
    Sessions,
    /// Store the key in the keychain, then the server and its sessions.
    SaveKey,
    /// Start the socket. It opens in the background: see
    /// [`ServerState`](super::ServerState).
    Connect,
}

impl fmt::Display for ProbeStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Normalize => "normalize",
            Self::Ping => "ping",
            Self::Version => "version",
            Self::Sessions => "sessions",
            Self::SaveKey => "save key",
            Self::Connect => "connect",
        })
    }
}

/// How far a [`ProbeStep`] got. Every step that starts reports `Running`,
/// then `Done` or `Failed`; nothing follows a `Failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepState {
    /// The step started.
    Running,
    /// The step finished. For [`ProbeStep::Version`] with a scoped key, that
    /// includes a 403: the version then stays unknown for now (R4).
    Done,
    /// The step failed, and with it the whole call.
    Failed,
}

/// Why a server wasn't added (R2), or why its new URL or key wasn't taken
/// (R6).
///
/// No message repeats the URL, which can hold credentials, the key, or the
/// server's own error text, which can hold phone numbers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AddServerError {
    /// The URL can't be used. The text says why, never the URL.
    #[error("the server URL can't be used: {0}")]
    InvalidUrl(&'static str),
    /// The key is empty or can't be sent in a header.
    #[error("the API key is empty or has characters a key can't have")]
    InvalidKey,
    /// Nothing answered: the host didn't resolve, refused the connection, or
    /// didn't answer in time.
    #[error("the server can't be reached: {0}")]
    Unreachable(NetworkKind),
    /// The TLS handshake or the certificate check failed.
    #[error("the secure connection (TLS) failed")]
    Tls,
    /// Something answered `/ping`, but not WAHA.
    #[error("this isn't a WAHA server")]
    NotWaha,
    /// 401: the server doesn't know the key.
    #[error("the API key is wrong")]
    WrongKey,
    /// 403 without a session name: the key probably reaches one session
    /// only. Ask for its name and try again.
    #[error("the key reaches one session only: its name is needed")]
    NeedsSessionName,
    /// The key doesn't reach a session with the given name.
    #[error("the key doesn't reach a session with this name")]
    ScopedSessionNotFound,
    /// A server with this URL and key scope is already there.
    #[error("this server is already added")]
    AlreadyAdded,
    /// The server answered a step with something none of the above covers,
    /// such as a 5xx.
    ///
    /// A 404 at [`ProbeStep::Version`] comes from a WAHA older than
    /// 2024.9.1, which has no `/api/server/version`.
    ///
    /// Never log the source's `message()` or pass it over the bridge: it can
    /// repeat phone numbers, and the secrets in a session's config.
    #[error("the server didn't accept the {step} request")]
    Api {
        /// The step that failed.
        step: ProbeStep,
        /// The server's answer.
        source: ApiError,
    },
    /// Something on this machine failed: the keychain, the database or the
    /// HTTP client.
    #[error(transparent)]
    Local(#[from] ServersError),
}

/// A URL and key that can be asked, checked before anything is sent.
pub(super) struct Target {
    pub(super) base: BaseUrl,
    client: WahaClient,
}

impl Target {
    /// Builds the client for `base` and `key`.
    pub(super) fn new(base: BaseUrl, key: &Secret) -> Result<Self, AddServerError> {
        let mut config = ClientConfig::new(base.url().clone());
        config.api_key = Some(ApiKey::new(key.expose()));
        // Someone is watching the steps and can try again at once. With the
        // default retries, a wrong address would take several times as long
        // to say so.
        config.retry.max_retries = 0;
        let client = WahaClient::new(config).map_err(config_error)?;
        Ok(Self { base, client })
    }
}

/// What a probe found out.
pub(super) struct Probed {
    /// `None` when a scoped key got 403 for it (R4).
    pub(super) environment: Option<WahaEnvironment>,
    pub(super) scope: KeyScope,
    pub(super) sessions: Vec<SessionInfo>,
}

/// The caller's progress callback.
pub(super) struct Progress<P>(pub(super) P);

impl<P: FnMut(ProbeStep, StepState)> Progress<P> {
    /// Runs one step and reports it. When the callback panics, the step
    /// fails, also if its work is done by then: the caller undoes it.
    pub(super) async fn step<T>(
        &mut self,
        step: ProbeStep,
        work: impl Future<Output = Result<T, AddServerError>>,
    ) -> Result<T, AddServerError> {
        self.report(step, StepState::Running)?;
        let result = work.await;
        let state = match result {
            Ok(_) => StepState::Done,
            Err(_) => StepState::Failed,
        };
        let reported = self.report(step, state);
        // The step's own error comes first: it says more.
        let value = result?;
        reported?;
        Ok(value)
    }

    /// Calls the callback. A key and rows may be stored by then, and only an
    /// error removes them again (R5), so a panic in it becomes one.
    fn report(&mut self, step: ProbeStep, state: StepState) -> Result<(), ServersError> {
        // Unwind safe: after an error no step runs, so a callback that
        // panicked isn't called again.
        catch_unwind(AssertUnwindSafe(|| (self.0)(step, state))).map_err(|_| {
            tracing::error!(%step, ?state, "the progress callback panicked");
            ServersError::TaskFailed
        })
    }
}

/// Runs `Ping`, `Version` and `Sessions`, and reports each one. Nothing is
/// stored.
pub(super) async fn run<P>(
    target: &Target,
    session_name: Option<&str>,
    progress: &mut Progress<P>,
) -> Result<Probed, AddServerError>
where
    P: FnMut(ProbeStep, StepState),
{
    let client = &target.client;
    progress
        .step(ProbeStep::Ping, async {
            client.ping().await.map_err(ping_error)
        })
        .await?;
    let environment = progress
        .step(ProbeStep::Version, version(client, session_name))
        .await?;
    let (scope, sessions) = progress
        .step(ProbeStep::Sessions, sessions(client, session_name))
        .await?;
    Ok(Probed {
        environment,
        scope,
        sessions,
    })
}

/// The server's version, or `None` when a scoped key may not ask (R4).
async fn version(
    client: &WahaClient,
    session_name: Option<&str>,
) -> Result<Option<WahaEnvironment>, AddServerError> {
    match client.server_version().await {
        Ok(environment) => Ok(Some(environment)),
        Err(ApiError::Forbidden { .. }) if session_name.is_some() => Ok(None),
        Err(ApiError::Forbidden { .. }) => Err(AddServerError::NeedsSessionName),
        Err(error) => Err(api_error(ProbeStep::Version, error)),
    }
}

/// What the key reaches: every session, or after a 403 the named one (R3).
async fn sessions(
    client: &WahaClient,
    session_name: Option<&str>,
) -> Result<(KeyScope, Vec<SessionInfo>), AddServerError> {
    match client.list_sessions(false).await {
        Ok(sessions) => return Ok((KeyScope::Admin, sessions)),
        Err(ApiError::Forbidden { .. }) => {}
        Err(error) => return Err(api_error(ProbeStep::Sessions, error)),
    }
    let name = session_name.ok_or(AddServerError::NeedsSessionName)?;
    match client.get_session(name, false).await {
        Ok(session) => Ok((KeyScope::Session(name.to_owned()), vec![session])),
        Err(ApiError::Forbidden { .. } | ApiError::NotFound { .. }) => {
            Err(AddServerError::ScopedSessionNotFound)
        }
        Err(error) => Err(api_error(ProbeStep::Sessions, error)),
    }
}

/// What a failed `Ping` means. It sent no key, so a 401 comes from something
/// in front of WAHA and says nothing about the key.
fn ping_error(error: ApiError) -> AddServerError {
    match error {
        ApiError::NotFound { .. } | ApiError::Decode { .. } => AddServerError::NotWaha,
        ApiError::Unauthorized { .. } => AddServerError::Api {
            step: ProbeStep::Ping,
            source: error,
        },
        error => api_error(ProbeStep::Ping, error),
    }
}

/// What a failed request that sent the key means.
fn api_error(step: ProbeStep, source: ApiError) -> AddServerError {
    match source {
        ApiError::Network {
            kind: NetworkKind::Tls,
            ..
        } => AddServerError::Tls,
        ApiError::Network { kind, .. } => AddServerError::Unreachable(kind),
        ApiError::Unauthorized { .. } => AddServerError::WrongKey,
        source => AddServerError::Api { step, source },
    }
}

/// Why the client for a URL and key couldn't be built.
fn config_error(error: ConfigError) -> AddServerError {
    match error {
        ConfigError::BaseUrl(reason) => AddServerError::InvalidUrl(reason),
        ConfigError::ApiKey => AddServerError::InvalidKey,
        error @ ConfigError::Http(_) => ServersError::HttpClient(error).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(status: u16) -> ApiError {
        let (message, trace_id) = (Some("no such 15550001111".to_owned()), None);
        match status {
            401 => ApiError::Unauthorized { message, trace_id },
            403 => ApiError::Forbidden { message, trace_id },
            404 => ApiError::NotFound { message, trace_id },
            200 => ApiError::Decode {
                status,
                message,
                trace_id,
            },
            500.. => ApiError::Server {
                status,
                message,
                trace_id,
            },
            _ => ApiError::Rejected {
                status,
                message,
                trace_id,
            },
        }
    }

    fn network(kind: NetworkKind) -> ApiError {
        ApiError::Network {
            kind,
            trace_id: None,
        }
    }

    /// R2: network failures are `Unreachable` with their kind, and TLS has
    /// its own error, at any step.
    #[test]
    fn network_failures_are_unreachable_and_tls_is_its_own_error() {
        for kind in [
            NetworkKind::Connect,
            NetworkKind::Dns,
            NetworkKind::Timeout,
            NetworkKind::Other,
        ] {
            for error in [
                ping_error(network(kind)),
                api_error(ProbeStep::Sessions, network(kind)),
            ] {
                assert!(
                    matches!(error, AddServerError::Unreachable(k) if k == kind),
                    "{error:?}"
                );
            }
        }
        for error in [
            ping_error(network(NetworkKind::Tls)),
            api_error(ProbeStep::Version, network(NetworkKind::Tls)),
        ] {
            assert!(matches!(error, AddServerError::Tls), "{error:?}");
        }
    }

    /// R2: a 404 or a 2xx that isn't `pong` is not WAHA. Other statuses say
    /// nothing about what is there: a gateway answers 502 while WAHA
    /// restarts.
    #[test]
    fn ping_answers_that_are_not_pong_are_not_waha_but_a_gateway_error_is_not_a_verdict() {
        for code in [404, 200] {
            let error = ping_error(status(code));
            assert!(
                matches!(error, AddServerError::NotWaha),
                "{code}: {error:?}"
            );
        }
        for code in [301, 403, 429, 502, 503] {
            let error = ping_error(status(code));
            assert!(
                matches!(&error, AddServerError::Api { step: ProbeStep::Ping, source }
                    if source.status() == Some(code)),
                "{code}: {error:?}"
            );
        }
    }

    /// R2: 401 is a wrong key, except at `Ping`, which sends no key: there it
    /// comes from something in front of WAHA.
    #[test]
    fn a_401_is_a_wrong_key_only_where_the_key_was_sent() {
        for step in [ProbeStep::Version, ProbeStep::Sessions] {
            let error = api_error(step, status(401));
            assert!(
                matches!(error, AddServerError::WrongKey),
                "{step}: {error:?}"
            );
        }
        let error = ping_error(status(401));
        assert!(
            matches!(
                error,
                AddServerError::Api {
                    step: ProbeStep::Ping,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    /// A server before 2024.9.1 has no version route. The spec names no error
    /// for it, so the answer is kept with its step.
    #[test]
    fn other_answers_keep_their_step_and_status() {
        for (step, code) in [
            (ProbeStep::Version, 404),
            (ProbeStep::Version, 200),
            (ProbeStep::Sessions, 500),
        ] {
            let error = api_error(step, status(code));
            assert!(
                matches!(&error, AddServerError::Api { step: s, source }
                    if *s == step && source.status() == Some(code)),
                "{step} {code}: {error:?}"
            );
        }
    }

    #[test]
    fn a_config_error_names_the_url_or_the_key() {
        let error = config_error(ConfigError::BaseUrl("the URL must not have a query"));
        assert!(
            matches!(
                error,
                AddServerError::InvalidUrl("the URL must not have a query")
            ),
            "{error:?}"
        );
        let error = config_error(ConfigError::ApiKey);
        assert!(matches!(error, AddServerError::InvalidKey), "{error:?}");
        let error = config_error(ConfigError::Http("no roots".to_owned()));
        assert!(
            matches!(
                error,
                AddServerError::Local(ServersError::HttpClient(ConfigError::Http(_)))
            ),
            "{error:?}"
        );
    }

    /// WAHA puts phone numbers in its error text.
    #[test]
    fn an_error_never_prints_the_servers_message() {
        let error = api_error(ProbeStep::Sessions, status(500));
        let source = std::error::Error::source(&error).expect("keeps the answer");
        let printed = format!("{error} {error:?} {source} {source:?}");
        assert!(!printed.contains("15550001111"), "{printed}");
    }
}
