//! `waha-ws`: WebSocket event stream for one WAHA server: connection, reconnect with backoff, envelope decoding and dedupe.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.
//!
//! [`WsClient::spawn`] starts one task per server (Plan §4.4). The task keeps
//! one socket open at `ws(s)://host[/subpath]/ws`, with the key in the
//! `x-api-key` query param, `session=*` (or one session name) and one
//! `events=` param per event in [`DEFAULT_EVENTS`]. It pings every 10 s,
//! drops the socket after 20 s without a frame, and reconnects with
//! exponential backoff and jitter (1 s to 30 s). Every frame is decoded into
//! an [`Envelope`] around a typed [`Event`], and an envelope whose id was
//! already seen is dropped. Signals and envelopes arrive in order on one
//! bounded channel of [`WsOutput`]; when it is full the reader waits.
//!
//! An event this build doesn't know, or a known event whose payload doesn't
//! decode, arrives as [`Event::Unknown`] with its payload as JSON. A frame
//! that isn't an envelope at all is dropped and logged without its content.
//!
//! The `recorder` feature adds `recorder`, a developer tool that saves
//! scrubbed payloads as test fixtures (spec M3-01). The app never has it.
//!
//! **Privacy and secrets:**
//! - The URL holds the API key. It is only ever logged after
//!   [`waha_types::redact::scrub`], as `x-api-key=***`, and [`ApiKey`] prints
//!   as `***`.
//! - tungstenite logs the raw handshake request, key included, at the `log`
//!   crate's trace level. This crate pins `log` with `max_level_debug` and
//!   `release_max_level_debug`, so that line is compiled out of every build
//!   that links it. Never remove that cap.
//! - The `Debug` output of [`Envelope`], [`Event`] and the payloads prints
//!   message text and phone numbers. Never log it at `info` or above.

#![warn(missing_docs)]

mod backoff;
mod client;
mod clock;
mod config;
mod connection;
mod de;
mod dedupe;
mod envelope;
mod error;
mod event;
mod output;
mod payload;
#[cfg(feature = "recorder")]
pub mod recorder;
mod supervisor;
mod tap;
mod tls;
mod url;

#[cfg(test)]
mod testing;

pub use client::{WsClient, WsHandle};
pub use config::{ApiKey, Backoff, DEFAULT_EVENTS, Heartbeat, Scope, WsConfig};
pub use envelope::Envelope;
pub use error::WsError;
pub use event::{EVENT_MODELS, Event, EventModel};
pub use output::{DisconnectReason, OUTPUT_CAPACITY, WsOutput, WsSignal};
pub use payload::{
    CallData, ChatArchive, ChatPresences, GroupInfo, GroupJoin, GroupLeave, GroupParticipantsEvent,
    GroupRef, GroupUpdate, Label, LabelChatAssociation, MessageAck, MessageEdited, MessageReaction,
    MessageRevoked, ParticipantsChange, PollRef, PollVote, PollVotePayload, Presence,
    PresenceStatus, Reaction,
};

// tungstenite's trace lines hold the raw handshake request, API key
// included. This fails the build if the `log` cap from the workspace
// manifest is ever lost.
const _: () = assert!(
    matches!(
        log::STATIC_MAX_LEVEL,
        log::LevelFilter::Off
            | log::LevelFilter::Error
            | log::LevelFilter::Warn
            | log::LevelFilter::Info
            | log::LevelFilter::Debug
    ),
    "log trace records must be compiled out (spec M1-09, R3)"
);

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// The internal crates this crate depends on, in the direction Plan §2 allows.
/// Checked by `just check-deps`; the list grows only by editing that table first.
pub fn internal_dependencies() -> [&'static str; 1] {
    [waha_types::crate_name()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "waha-ws");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(super::internal_dependencies(), ["waha-types"]);
    }
}
