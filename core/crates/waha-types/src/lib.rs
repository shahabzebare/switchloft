//! `waha-types`: IDs, enums and DTOs shared by every crate: server and session keys, chat and message IDs, acks, engines, versions and session status.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.
//!
//! Decoding is lenient: unknown fields are ignored, optional and nullable
//! fields are `Option`, and enums from WAHA fall back to an `Unknown`
//! variant, so a newer WAHA never breaks decoding.
//!
//! A field of the wrong type gives `None` (or the fallback) instead of
//! failing its parent in the models on every envelope ([`MeInfo`] apart from
//! `id`, and [`WahaEnvironment`]), in [`StatusData`], in a message's ack,
//! flags and nested objects, and in a group member's `role`. The rest is
//! strict, and a wrong type there fails the payload: ids (`WaMessage.id`,
//! `MeInfo.id`, `GroupParticipant.id`), `WaMessage.timestamp`,
//! `SessionStatusBody.status`, and the other plain text fields of messages,
//! group members and status bodies.
//!
//! **Privacy:** chat and message ids, [`MeInfo`], [`GroupParticipant`] and
//! [`WaMessage`] contain phone numbers or message text. Never log their
//! `Debug` or `Display` output at `info` or above. [`StatusData`] can hold
//! passkey secrets and the engine's raw text: log `status.as_str()` and the
//! [`FailedEvent`] instead.

#![warn(missing_docs)]

// Modules are private: every public item has one path, at the crate root.
mod ack;
mod de;
mod ids;
mod message;
mod server;
mod session;
mod wire;

pub use ack::Ack;
pub use ids::{ChatId, IdError, MessageId, ServerId, SessionKey, TempId, UserPart};
pub use message::{GroupParticipant, GroupRole, WaLocation, WaMedia, WaMessage, WaReplyTo};
pub use server::{Engine, Tier, VersionError, WahaEnvironment, WahaVersion, WorkerInfo};
pub use session::{
    CappingStatus, FailedEvent, FailedReason, MeInfo, MessageCapping, PasskeyChallenge,
    PasskeyCredential, ReachoutTimelock, SessionStatus, SessionStatusBody, StatusData, StatusEntry,
};
pub use wire::{Field, Model, Shape, WireType};
#[doc(hidden)]
pub use wire::{camel_case, decoded_fields};

pub mod redact;

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "waha-types");
    }

    /// R14 regression guard: no shared model rejects unknown fields. (It
    /// can't fail without `deny_unknown_fields`, so it guards rather than
    /// drives the change.)
    #[test]
    fn shared_models_ignore_unknown_fields() {
        let me: Result<MeInfo, _> = serde_json::from_value(json!({
            "id": "1@c.us", "pushName": "x", "newField": [1], "lid": null,
            "reachoutTimelock": { "enforcementType": "DEFAULT", "isActive": false, "extra": 1 },
            "messageCapping": { "cappingStatus": "NONE", "totalQuota": -1, "usedQuota": 0, "extra": {} }
        }));
        let me = me.expect("MeInfo ignores unknown fields");
        assert!(me.reachout_timelock.is_some() && me.message_capping.is_some());

        let env: Result<WahaEnvironment, _> = serde_json::from_value(json!({
            "version": "2026.10.1", "engine": "GOWS", "tier": "CORE", "region": "eu",
            "worker": { "id": "w", "load": 0.5 }
        }));
        env.expect("WahaEnvironment ignores unknown fields");

        let participant: Result<GroupParticipant, _> = serde_json::from_value(json!({
            "id": "1@lid", "pn": "1@c.us", "role": "admin", "tag": "Manager", "joinedAt": 1
        }));
        participant.expect("GroupParticipant ignores unknown fields");

        let status: Result<SessionStatusBody, _> = serde_json::from_value(json!({
            "name": "default", "status": "WORKING", "statuses": [{ "status": "WORKING", "timestamp": 1, "by": "x" }],
            "data": null, "engine": "GOWS"
        }));
        status.expect("SessionStatusBody ignores unknown fields");

        let message: Result<WaMessage, _> = serde_json::from_value(json!({
            "id": "true_1@c.us_A", "timestamp": 1, "from": "1@c.us", "fromMe": true, "_data": {},
            "isForwarded": true, "media": { "url": null, "size": 10 },
            "location": { "latitude": "1", "longitude": "2", "accuracy": 3 },
            "replyTo": { "id": "B", "_data": {}, "isStatus": false }
        }));
        message.expect("WaMessage ignores unknown fields");
    }
}
