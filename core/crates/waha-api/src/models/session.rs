//! Sessions and their config (spec M1-04, R5 and R6; research sessions §4.1
//! to §4.3).
//!
//! `PUT /api/sessions/{s}` replaces the whole config, so a config that was
//! read must go back exactly as it came, apart from the edit. The config
//! models therefore keep everything: each field is a [`ConfigField`], and
//! each object keeps the keys this build doesn't know in `extra`.

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Number, Value};
use waha_types::{MeInfo, SessionStatus, Shape, WireType, wire_model};

use super::null_as_default;

/// Implements `Debug` as the type's name only, for types whose values are or
/// can hold secrets.
macro_rules! opaque_debug {
    ($($name:ident),+ $(,)?) => {
        $(impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })+
    };
}
pub(crate) use opaque_debug;

/// A session, from `GET /api/sessions` and `GET /api/sessions/{s}`.
///
/// The engine isn't here. Since 2026.12.1 WAHA's spec declares it on the
/// detailed `GET /api/sessions/{s}` only, not on the list, and the engine is
/// server-wide. It comes from `server_version()` and from event envelopes.
///
/// **Privacy:** `me` holds the account's phone number and name. Never log a
/// session at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    /// The session's name, which is also its id.
    pub name: String,
    /// The session's status.
    pub status: SessionStatus,
    /// The logged-in account, or `None` when there is none.
    pub me: Option<MeInfo>,
    /// The id of the WAHA worker that runs the session.
    pub assigned_worker: Option<String>,
    /// An untyped object whose meaning WAHA doesn't document, as sent.
    #[serde(default)]
    pub presence: Value,
    /// When the session last did something. `null` gives the default, so that
    /// one such session doesn't lose the whole list.
    #[serde(default, deserialize_with = "null_as_default")]
    pub timestamps: SessionTimestamps,
    /// The session's config. Webhooks set through the server's environment
    /// aren't in it.
    pub config: Option<SessionConfig>,
    /// The session's apps, only when the request asked to expand them.
    pub apps: Option<Vec<App>>,
}

wire_model!(response SessionInfo {
    name, status, me, assigned_worker, presence, timestamps, config, apps,
});

/// `SessionInfo.timestamps`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTimestamps {
    /// The last activity. **WAHA doesn't document the unit**, so don't
    /// compute with it before checking. A float is rounded down, and
    /// anything else that isn't a number gives `None`.
    #[serde(default, deserialize_with = "lenient_whole_number")]
    pub activity: Option<i64>,
}

wire_model!(response SessionTimestamps { activity });

fn lenient_whole_number<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let rounded = || value.as_f64().map(|number| number.floor() as i64);
    Ok(value.as_i64().or_else(rounded))
}

/// A session as the calls that change one return it: create, update, start,
/// stop, restart and logout.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    /// The session's name.
    pub name: String,
    /// The session's status right after the call.
    pub status: SessionStatus,
    /// The session's config.
    pub config: Option<SessionConfig>,
}

wire_model!(response SessionDto { name, status, config });

/// The body of `POST /api/sessions`. A part that is `None` is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCreateRequest {
    /// The session's name. WAHA makes one up when it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether to start the session too. WAHA starts it when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<bool>,
    /// The session's config.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<SessionConfig>,
    /// The session's apps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apps: Option<Vec<App>>,
}

wire_model!(request SessionCreateRequest { name, start, config, apps });

/// The body of `PUT /api/sessions/{s}`. A part that is `None` is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdateRequest {
    /// The **whole** new config: WAHA replaces the old one with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<SessionConfig>,
    /// The session's apps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apps: Option<Vec<App>>,
}

wire_model!(request SessionUpdateRequest { config, apps });

/// One field of a session's config, kept so that it goes back to WAHA as it
/// came: a missing key stays missing, `null` stays `null`, and a value this
/// build can't type is kept instead of failing the whole session.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum ConfigField<T> {
    /// The key is missing.
    #[default]
    Missing,
    /// The key has a value of the expected type.
    Set(T),
    /// The key is `null`, or has a value of another type. As sent.
    Raw(Value),
}

impl<T> ConfigField<T> {
    /// The value, when there is one of the expected type.
    pub fn get(&self) -> Option<&T> {
        match self {
            ConfigField::Set(value) => Some(value),
            ConfigField::Missing | ConfigField::Raw(_) => None,
        }
    }

    /// Whether the key is missing.
    pub fn is_missing(&self) -> bool {
        matches!(self, ConfigField::Missing)
    }
}

impl<T> From<T> for ConfigField<T> {
    fn from(value: T) -> Self {
        ConfigField::Set(value)
    }
}

/// Like an `Option`: a missing key stays missing.
impl<T: WireType> WireType for ConfigField<T> {
    const OPTIONAL: bool = true;

    fn shape() -> Shape {
        T::shape()
    }
}

impl<T: fmt::Debug> fmt::Debug for ConfigField<T> {
    /// A `Raw` value is not shown: it can hold anything.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigField::Missing => f.write_str("Missing"),
            ConfigField::Set(value) => f.debug_tuple("Set").field(value).finish(),
            ConfigField::Raw(_) => f.write_str("Raw(..)"),
        }
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for ConfigField<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(match T::deserialize(&value) {
            Ok(typed) => ConfigField::Set(typed),
            Err(_) => ConfigField::Raw(value),
        })
    }
}

impl<T: Serialize> Serialize for ConfigField<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            // Structs leave a missing field out; this is for any other place.
            ConfigField::Missing => serializer.serialize_none(),
            ConfigField::Set(value) => value.serialize(serializer),
            ConfigField::Raw(value) => value.serialize(serializer),
        }
    }
}

/// `SessionConfig` (research sessions §4.2, engines §2.5).
///
/// It can hold secrets: the proxy password, webhook HMAC keys and header
/// values. `Debug` shows none of it, and the API returns it in plain text,
/// so never log its JSON.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionConfig {
    /// Free-form data that WAHA repeats in every event. Documented as a map
    /// of strings; other values are kept as they are.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub metadata: ConfigField<Map<String, Value>>,
    /// The proxy for this session, instead of the server's.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub proxy: ConfigField<ProxyConfig>,
    /// Verbose server logs for this session.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub debug: ConfigField<bool>,
    /// The chat types whose events and storage are dropped.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub ignore: ConfigField<IgnoreConfig>,
    /// How the session shows up in the phone's "Linked devices".
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub client: ConfigField<ClientDeviceConfig>,
    /// NOWEB settings.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub noweb: ConfigField<NowebConfig>,
    /// GOWS settings.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub gows: ConfigField<GowsConfig>,
    /// WEBJS settings.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub webjs: ConfigField<WebjsConfig>,
    /// The session's own webhooks.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub webhooks: ConfigField<Vec<WebhookConfig>>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request SessionConfig {
    metadata, proxy, debug, ignore, client, noweb, gows, webjs, webhooks,
} open { extra });

/// `SessionConfig.proxy`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxyConfig {
    /// `host:port`, without a scheme. WAHA requires it.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub server: ConfigField<String>,
    /// The proxy's user name.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub username: ConfigField<String>,
    /// The proxy's password, a secret.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub password: ConfigField<String>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request ProxyConfig { server, username, password } open { extra });

/// `SessionConfig.ignore`: `true` drops the events (and on GOWS and NOWEB the
/// storage) of that chat type. The server's defaults apply to what is left
/// out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IgnoreConfig {
    /// Status updates (stories).
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub status: ConfigField<bool>,
    /// Groups.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub groups: ConfigField<bool>,
    /// Channels.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub channels: ConfigField<bool>,
    /// Broadcast lists, without status updates.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub broadcast: ConfigField<bool>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request IgnoreConfig { status, groups, channels, broadcast } open { extra });

/// `SessionConfig.client`: the name in "Linked devices". GOWS ignores it and
/// reads the server's environment instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientDeviceConfig {
    /// The device name. Pairing by code is likely to fail with one set.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub device_name: ConfigField<String>,
    /// The browser name, such as `Firefox`.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub browser_name: ConfigField<String>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request ClientDeviceConfig { device_name, browser_name } open { extra });

/// `SessionConfig.noweb`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NowebConfig {
    /// Whether the session goes online when it starts. WAHA requires it when
    /// `noweb` is sent.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub mark_online: ConfigField<bool>,
    /// The message store.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub store: ConfigField<NowebStoreConfig>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request NowebConfig { mark_online, store } open { extra });

/// `SessionConfig.noweb.store`. Don't change it after pairing: the chat
/// history can be lost.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NowebStoreConfig {
    /// Whether chats, contacts and messages are stored. The APIs for them
    /// need it.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub enabled: ConfigField<bool>,
    /// Whether pairing downloads the long history (about a year) instead of
    /// about three months.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub full_sync: ConfigField<bool>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request NowebStoreConfig { enabled, full_sync } open { extra });

/// `SessionConfig.gows`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GowsConfig {
    /// What GOWS stores.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub storage: ConfigField<GowsStorageConfig>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request GowsConfig { storage } open { extra });

/// `SessionConfig.gows.storage`: what GOWS stores. A key that is missing or
/// `null` means enabled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GowsStorageConfig {
    /// Messages.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub messages: ConfigField<bool>,
    /// Groups.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub groups: ConfigField<bool>,
    /// Chats.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub chats: ConfigField<bool>,
    /// Labels.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub labels: ConfigField<bool>,
    /// Contacts. Without them chats have no contact names.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub contacts: ConfigField<bool>,
    /// The keys that decrypt poll votes, event responses and bot messages.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub message_secrets: ConfigField<bool>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request GowsStorageConfig {
    messages, groups, chats, labels, contacts, message_secrets,
} open { extra });

/// `SessionConfig.webjs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebjsConfig {
    /// Emits the engine events that `presence.update` and `message.ack` need.
    /// It can hurt performance and stability.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub tags_events_on: ConfigField<bool>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request WebjsConfig { tags_events_on } open { extra });

/// One entry of `SessionConfig.webhooks` (research receiving §1.2).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookConfig {
    /// Where WAHA posts the events. WAHA requires it.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub url: ConfigField<String>,
    /// The event names, or `*` for all. WAHA requires it.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub events: ConfigField<Vec<String>>,
    /// Signs the requests.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub hmac: ConfigField<WebhookHmac>,
    /// How failed requests are retried.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub retries: ConfigField<WebhookRetries>,
    /// Headers added to every request.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub custom_headers: ConfigField<Vec<WebhookHeader>>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request WebhookConfig { url, events, hmac, retries, custom_headers } open { extra });

/// `hmac` of a webhook.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookHmac {
    /// The signing key, a secret.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub key: ConfigField<String>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request WebhookHmac { key } open { extra });

/// `retries` of a webhook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookRetries {
    /// `constant`, `linear` or `exponential`.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub policy: ConfigField<String>,
    /// The delay in seconds.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub delay_seconds: ConfigField<Number>,
    /// How often to retry.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub attempts: ConfigField<Number>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request WebhookRetries { policy, delay_seconds, attempts } open { extra });

/// One entry of a webhook's `customHeaders`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookHeader {
    /// The header's name.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub name: ConfigField<String>,
    /// The header's value, which can be a secret such as a token.
    #[serde(skip_serializing_if = "ConfigField::is_missing")]
    pub value: ConfigField<String>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request WebhookHeader { name, value } open { extra });

/// An app of a session (research sessions §4.3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// The app's id.
    pub id: String,
    /// The session it belongs to.
    pub session: String,
    /// Which app it is, such as `chatwoot` or `calls`.
    pub app: String,
    /// The app's own settings, as sent. They can hold secrets such as access
    /// tokens.
    pub config: Value,
    /// Whether the app runs. A missing key means it does.
    #[serde(default, skip_serializing_if = "ConfigField::is_missing")]
    pub enabled: ConfigField<bool>,
    /// Keys this build doesn't know, as sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

wire_model!(request App { id, session, app, config, enabled } open { extra });

opaque_debug!(
    SessionConfig,
    ProxyConfig,
    WebhookConfig,
    WebhookHmac,
    WebhookHeader,
    App,
);

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn config(value: &Value) -> SessionConfig {
        serde_json::from_value(value.clone()).expect("config decodes")
    }

    fn encoded<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).expect("serializes")
    }

    /// AC4, first half: research sessions §4.1, and a session that is not
    /// logged in.
    #[test]
    fn session_info_decodes_the_list_example() {
        let sessions: Vec<SessionInfo> = serde_json::from_value(json!([
            {
                "name": "default",
                "status": "WORKING",
                "me": {
                    "id": "11111111111@c.us", "lid": "123123@lid",
                    "jid": "123123:123@s.whatsapp.net", "pushName": "WAHA",
                    "reachoutTimelock": null, "messageCapping": null
                },
                "engine": { "engine": "NOWEB" },
                "assignedWorker": "waha",
                "presence": {},
                "timestamps": { "activity": 1_700_000_000_000_i64 },
                "config": { "metadata": { "user.id": "123" } },
                "apps": [{ "id": "app_1", "session": "default", "app": "calls",
                           "config": { "reject": true }, "enabled": true }]
            },
            {
                "name": "new", "status": "SCAN_QR_CODE", "me": null, "assignedWorker": "waha",
                "presence": { "anything": 1 }, "timestamps": { "activity": null }, "config": {}
            }
        ]))
        .expect("the list decodes");

        let [working, new] = &sessions[..] else {
            panic!("two sessions, got {}", sessions.len());
        };
        assert_eq!(
            (working.name.as_str(), &working.status),
            ("default", &SessionStatus::Working)
        );
        let me = working.me.as_ref().expect("logged in");
        assert_eq!(me.id, "11111111111@c.us");
        assert_eq!(working.assigned_worker.as_deref(), Some("waha"));
        assert_eq!(working.presence, json!({}));
        assert_eq!(working.timestamps.activity, Some(1_700_000_000_000));
        let metadata = working.config.as_ref().and_then(|c| c.metadata.get());
        assert_eq!(metadata.expect("metadata")["user.id"], "123");
        let apps = working.apps.as_ref().expect("apps");
        assert_eq!(
            (apps[0].app.as_str(), apps[0].enabled.get()),
            ("calls", Some(&true))
        );

        assert_eq!(new.status, SessionStatus::ScanQrCode);
        assert_eq!((&new.me, &new.apps), (&None, &None));
        assert_eq!(new.presence, json!({ "anything": 1 }));
        assert_eq!(new.timestamps.activity, None);
        assert_eq!(new.config, Some(SessionConfig::default()));
    }

    #[test]
    fn session_info_needs_only_a_name_and_a_status() {
        let session: SessionInfo =
            serde_json::from_value(json!({ "name": "old", "status": "HIBERNATING" }))
                .expect("decodes");
        assert_eq!(
            session.status,
            SessionStatus::Unknown("HIBERNATING".to_owned())
        );
        assert_eq!((session.config, session.presence), (None, Value::Null));
    }

    /// The unit isn't documented, so a fraction of it must not lose the list.
    #[test]
    fn activity_that_is_not_a_whole_number_does_not_fail_the_session() {
        for (activity, expected) in [
            (json!(1_700_000_000), Some(1_700_000_000)),
            (json!(1_700_000_000.75), Some(1_700_000_000)),
            (json!("yesterday"), None),
            (json!({}), None),
        ] {
            let session: SessionInfo = serde_json::from_value(json!({
                "name": "a", "status": "WORKING", "timestamps": { "activity": activity }
            }))
            .expect("decodes");
            assert_eq!(session.timestamps.activity, expected, "{activity}");
        }
    }

    #[test]
    fn config_fields_are_typed() {
        let config = config(&json!({
            "metadata": { "user.id": "123" },
            "proxy": { "server": "localhost:3128", "username": "u", "password": "p" },
            "debug": true,
            "ignore": { "status": true, "groups": false, "channels": true, "broadcast": false },
            "client": { "deviceName": "MacOS", "browserName": "Firefox" },
            "noweb": { "markOnline": true, "store": { "enabled": true, "fullSync": false } },
            "gows": { "storage": { "messages": true, "groups": false, "chats": true,
                                   "labels": false, "contacts": true, "messageSecrets": false } },
            "webjs": { "tagsEventsOn": true },
            "webhooks": [{
                "url": "https://example.com/hook", "events": ["message", "session.status"],
                "hmac": { "key": "secret" },
                "retries": { "policy": "constant", "delaySeconds": 2, "attempts": 15 },
                "customHeaders": [{ "name": "X-My-Custom-Header", "value": "Value" }]
            }]
        }));
        assert!(config.extra.is_empty());
        assert_eq!(config.metadata.get().expect("metadata")["user.id"], "123");
        assert_eq!(config.debug.get(), Some(&true));

        let text = |field: &ConfigField<String>| field.get().cloned().expect("text");
        let proxy = config.proxy.get().expect("proxy");
        assert_eq!(
            [&proxy.server, &proxy.username, &proxy.password].map(text),
            ["localhost:3128", "u", "p"]
        );
        let client = config.client.get().expect("client");
        assert_eq!(
            [&client.device_name, &client.browser_name].map(text),
            ["MacOS", "Firefox"]
        );

        let flag = |field: &ConfigField<bool>| *field.get().expect("a flag");
        let ignore = config.ignore.get().expect("ignore");
        assert_eq!(
            [
                &ignore.status,
                &ignore.groups,
                &ignore.channels,
                &ignore.broadcast
            ]
            .map(flag),
            [true, false, true, false]
        );
        let noweb = config.noweb.get().expect("noweb");
        let store = noweb.store.get().expect("store");
        assert_eq!(
            [&noweb.mark_online, &store.enabled, &store.full_sync].map(flag),
            [true, true, false]
        );
        let gows = config.gows.get().expect("gows");
        let storage = gows.storage.get().expect("storage");
        assert_eq!(
            [
                &storage.messages,
                &storage.groups,
                &storage.chats,
                &storage.labels,
                &storage.contacts,
                &storage.message_secrets
            ]
            .map(flag),
            [true, false, true, false, true, false]
        );
        let webjs = config.webjs.get().expect("webjs");
        assert!(flag(&webjs.tags_events_on));

        let webhook = &config.webhooks.get().expect("webhooks")[0];
        assert_eq!(text(&webhook.url), "https://example.com/hook");
        assert_eq!(webhook.events.get().expect("events").len(), 2);
        assert_eq!(text(&webhook.hmac.get().expect("hmac").key), "secret");
        let retries = webhook.retries.get().expect("retries");
        assert_eq!(text(&retries.policy), "constant");
        assert_eq!(
            (retries.delay_seconds.get(), retries.attempts.get()),
            (Some(&Number::from(2)), Some(&Number::from(15)))
        );
        let header = &webhook.custom_headers.get().expect("headers")[0];
        assert_eq!(
            [&header.name, &header.value].map(text),
            ["X-My-Custom-Header", "Value"]
        );
    }

    /// AC4, second half: webhooks, metadata, apps, `gows.storage`, and
    /// unknown keys at every level, each re-encoded as it came. `null`s and
    /// values of an unexpected type count too.
    #[test]
    fn config_and_apps_are_encoded_back_as_they_came() {
        let input = json!({
            "config": {
                "metadata": { "user.id": "123", "level": 3, "tags": ["a", null] },
                "proxy": null,
                "debug": "verbose",
                "ignore": { "status": null, "newsletters": true },
                "client": { "deviceName": null, "platform": "DESKTOP" },
                "noweb": { "store": { "enabled": true, "engine": { "kind": "sqlite" } } },
                "gows": {
                    "storage": { "messages": true, "contacts": false, "messageSecrets": null,
                                 "calls": { "days": 30.5 } },
                    "keepalive": [8, 12]
                },
                "webjs": { "tagsEventsOn": false, "cache": null },
                "webhooks": [
                    {
                        "url": "https://example.com/hook",
                        "events": ["message", "session.status"],
                        "hmac": { "key": null, "algorithm": "sha512" },
                        "retries": { "policy": "constant", "delaySeconds": 0.5, "attempts": 15,
                                     "jitter": { "percent": 20 } },
                        "customHeaders": [{ "name": "X-A", "value": "1", "secret": true }],
                        "batch": { "size": 10 }
                    },
                    { "url": "https://example.com/second", "events": [], "customHeaders": null }
                ],
                "futureSection": { "nested": { "deep": [1, -2, 18_446_744_073_709_551_615_u64] } }
            },
            "apps": [
                { "id": "app_1", "session": "default", "app": "chatwoot",
                  "config": { "url": "https://example.com", "accountId": 1, "more": null },
                  "enabled": null, "version": 2 },
                { "id": "app_2", "session": "default", "app": "calls", "config": {} }
            ]
        });
        let session: SessionInfo = serde_json::from_value(json!({
            "name": "default", "status": "WORKING",
            "config": input["config"], "apps": input["apps"]
        }))
        .expect("decodes");
        let update = SessionUpdateRequest {
            config: session.config,
            apps: session.apps,
        };
        assert_eq!(encoded(&update), input);
    }

    /// A value set by the app is sent, and a removed one is not.
    #[test]
    fn edited_fields_replace_what_the_server_sent() {
        let mut config = config(&json!({ "proxy": null, "debug": true, "new": 1 }));
        config.proxy = ProxyConfig {
            server: "localhost:3128".to_owned().into(),
            ..ProxyConfig::default()
        }
        .into();
        config.debug = ConfigField::Missing;
        assert_eq!(
            encoded(&config),
            json!({ "proxy": { "server": "localhost:3128" }, "new": 1 })
        );
    }

    #[test]
    fn debug_shows_no_value_of_a_config_or_app() {
        let secret = "s3cr3t";
        let config = config(&json!({
            "metadata": { "note": secret },
            "proxy": { "password": secret },
            "ignore": secret,
            "webhooks": [{ "url": secret, "hmac": { "key": secret },
                           "customHeaders": [{ "value": secret }] }]
        }));
        let app: App = serde_json::from_value(json!({
            "id": "app_1", "session": "a", "app": "chatwoot", "config": { "token": secret }
        }))
        .expect("app decodes");
        let request = SessionUpdateRequest {
            config: Some(config.clone()),
            apps: Some(vec![app]),
        };
        let webhook = &config.webhooks.get().expect("webhooks")[0];
        for shown in [
            format!("{request:?}"),
            format!("{:?}", config.proxy),
            format!("{:?}", config.ignore),
            format!(
                "{webhook:?} {:?} {:?}",
                webhook.hmac, webhook.custom_headers
            ),
        ] {
            assert!(!shown.contains(secret), "{shown}");
            assert!(shown.contains(".."), "{shown}");
        }
    }

    fn arb_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            "\\PC{0,6}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 48, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                arb_object(inner),
            ]
        })
    }

    /// Mostly known keys, so that typed fields get values of every type.
    fn arb_object(value: impl Strategy<Value = Value>) -> impl Strategy<Value = Value> {
        let key = proptest::sample::select(vec![
            "metadata",
            "proxy",
            "server",
            "password",
            "debug",
            "ignore",
            "status",
            "client",
            "deviceName",
            "noweb",
            "markOnline",
            "store",
            "enabled",
            "gows",
            "storage",
            "messages",
            "webjs",
            "tagsEventsOn",
            "webhooks",
            "url",
            "events",
            "hmac",
            "key",
            "retries",
            "policy",
            "attempts",
            "customHeaders",
            "name",
            "value",
            "unknown",
            "extra",
        ]);
        prop::collection::btree_map(key, value, 0..8).prop_map(|map| {
            Value::Object(map.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
        })
    }

    proptest! {
        /// R6 for any object at all: it decodes, and comes back the same.
        #[test]
        fn any_config_object_is_encoded_back_as_it_came(
            input in arb_object(arb_json()),
        ) {
            prop_assert_eq!(encoded(&config(&input)), input);
        }
    }
}
