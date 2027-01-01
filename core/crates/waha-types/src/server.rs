//! What a WAHA server reports about itself: engine, tier and version
//! (research sessions §4.10, receiving §2).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::{wire_leaf, wire_model};

/// The WhatsApp engine a server or session runs. Unknown names from a newer
/// WAHA decode to [`Engine::Unknown`].
///
/// **Only the string form decodes**, as in `WAHAEnvironment.engine` and the
/// event envelope's `engine` (research receiving §2). The docs show session
/// info with an object instead, `"engine": {"engine": "NOWEB"}` (research
/// sessions §1 and §4.1), and that decodes to `Unknown` with no warning. So
/// #25 must unwrap `SessionInfo.engine` before decoding it, or take the
/// engine from [`WahaEnvironment`] (`GET /api/server/version`) or the event
/// envelope, as research advises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Engine {
    /// `WEBJS`: whatsapp-web.js in a browser.
    Webjs,
    /// `WPP`: wppconnect in a browser.
    Wpp,
    /// `NOWEB`: Baileys, no browser.
    Noweb,
    /// `GOWS`: whatsmeow, no browser.
    Gows,
    /// An engine this build doesn't know, or none reported.
    #[default]
    Unknown,
}

impl<'de> Deserialize<'de> for Engine {
    /// Any JSON value decodes: a name this build doesn't know, `null` or a
    /// value that isn't a string gives `Unknown`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = Value::deserialize(deserializer)?;
        Ok(match name.as_str().unwrap_or_default() {
            "WEBJS" => Engine::Webjs,
            "WPP" => Engine::Wpp,
            "NOWEB" => Engine::Noweb,
            "GOWS" => Engine::Gows,
            _ => Engine::Unknown,
        })
    }
}

/// The server's tier. Since WAHA 2026.6.1 Plus is part of Core, so the tier
/// only matters on older servers (research apps §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tier {
    /// `CORE`
    Core,
    /// `PLUS`
    Plus,
    /// A tier this build doesn't know, or none reported.
    #[default]
    Unknown,
}

impl<'de> Deserialize<'de> for Tier {
    /// Any JSON value decodes: a tier this build doesn't know, `null` or a
    /// value that isn't a string gives `Unknown`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = Value::deserialize(deserializer)?;
        Ok(match name.as_str().unwrap_or_default() {
            "CORE" => Tier::Core,
            "PLUS" => Tier::Plus,
            _ => Tier::Unknown,
        })
    }
}

/// Why a version string isn't a WAHA CalVer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VersionError {
    /// Not three dot-separated numbers, `YYYY.M.BUILD` (for example `latest`).
    #[error("WAHA version is not YYYY.M.BUILD")]
    NotCalVer,
}

/// A WAHA server version, CalVer `YYYY.M.BUILD`, such as `2026.10.1`.
///
/// It compares numerically (`2026.10.1 > 2026.9.2`) and keeps the original
/// string for display. Equality, order and hashing use only the numbers, so
/// `2026.03.1 == 2026.3.1`.
#[derive(Debug, Clone)]
pub struct WahaVersion {
    year: u32,
    month: u32,
    build: u32,
    raw: Cow<'static, str>,
}

impl WahaVersion {
    /// 2024.9.1: the per-session lifecycle routes, `POST
    /// /api/sessions/{name}/start` and the rest, and `GET
    /// /api/server/version`. Older servers have only the deprecated routes
    /// (research apps §8.3).
    pub const V2024_9_1: WahaVersion = WahaVersion::known(2024, 9, 1, "2024.9.1");
    /// 2025.4.2: `POST /api/{session}/chats/{chatId}/messages/read`, the
    /// Read messages API (research apps §8.3).
    pub const V2025_4_2: WahaVersion = WahaVersion::known(2025, 4, 2, "2025.4.2");
    /// 2026.3.1: NOWEB and GOWS merge `@lid` and `@c.us` chats, and the
    /// `merge` query param exists (research receiving §6, apps §8.3).
    pub const V2026_3_1: WahaVersion = WahaVersion::known(2026, 3, 1, "2026.3.1");
    /// 2026.4.3: `GET /api/{session}/new-message-id`, custom message ids on
    /// send, API key scopes and `?x-api-key=` auth (research apps §8.3).
    pub const V2026_4_3: WahaVersion = WahaVersion::known(2026, 4, 3, "2026.4.3");
    /// 2026.6.1: WAHA Plus merged into Core, so tier limits no longer apply
    /// (research apps §6.1, channels §1).
    pub const V2026_6_1: WahaVersion = WahaVersion::known(2026, 6, 1, "2026.6.1");
    /// 2026.7.1: GOWS passkey pairing and `me.reachoutTimelock` (research
    /// apps §8.3, engines §7).
    pub const V2026_7_1: WahaVersion = WahaVersion::known(2026, 7, 1, "2026.7.1");
    /// 2026.8.1: message capping, `GET /api/sessions/{s}/capping` (research
    /// apps §8.3).
    pub const V2026_8_1: WahaVersion = WahaVersion::known(2026, 8, 1, "2026.8.1");
    /// 2026.8.2: `POST /api/sendSticker`, group join requests and a logout
    /// that purges the apps' data (research apps §8.3, sending §10,
    /// contacts §6).
    pub const V2026_8_2: WahaVersion = WahaVersion::known(2026, 8, 2, "2026.8.2");
    /// 2026.10.1: group member tags and their event (research apps §8.3,
    /// contacts §6, "Feature → minimum server version").
    pub const V2026_10_1: WahaVersion = WahaVersion::known(2026, 10, 1, "2026.10.1");

    const fn known(year: u32, month: u32, build: u32, raw: &'static str) -> Self {
        Self {
            year,
            month,
            build,
            raw: Cow::Borrowed(raw),
        }
    }

    /// Parses `YYYY.M.BUILD`: exactly three parts of ASCII digits.
    ///
    /// # Errors
    ///
    /// [`VersionError::NotCalVer`] for anything else, such as `latest`,
    /// `v2026.10.1` or `2026.10.1-beta`.
    pub fn parse(s: &str) -> Result<Self, VersionError> {
        let mut parts = s.split('.');
        let (Some(year), Some(month), Some(build), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(VersionError::NotCalVer);
        };
        Ok(Self {
            year: calver_part(year)?,
            month: calver_part(month)?,
            build: calver_part(build)?,
            raw: Cow::Owned(s.to_owned()),
        })
    }

    fn key(&self) -> (u32, u32, u32) {
        (self.year, self.month, self.build)
    }

    /// The year part.
    pub fn year(&self) -> u32 {
        self.year
    }

    /// The month part.
    pub fn month(&self) -> u32 {
        self.month
    }

    /// The build part.
    pub fn build(&self) -> u32 {
        self.build
    }

    /// The version exactly as the server reported it.
    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

impl PartialEq for WahaVersion {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for WahaVersion {}

impl PartialOrd for WahaVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WahaVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key().cmp(&other.key())
    }
}

impl Hash for WahaVersion {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl fmt::Display for WahaVersion {
    /// The original string.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

/// One CalVer part: non-empty ASCII digits that fit a `u32`. `u32::from_str`
/// alone would also accept a leading `+`.
fn calver_part(part: &str) -> Result<u32, VersionError> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(VersionError::NotCalVer);
    }
    part.parse().map_err(|_| VersionError::NotCalVer)
}

impl FromStr for WahaVersion {
    type Err = VersionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// `WAHAEnvironment`: `GET /api/server/version`, and `environment` on every
/// event envelope (research sessions §4.10, receiving §2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WahaEnvironment {
    /// The version string as reported, if any. Kept as text so an odd version
    /// never fails decoding; [`WahaEnvironment::waha_version`] parses it.
    /// `None` when missing or not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub version: Option<String>,
    /// The server's default engine. `Unknown` when missing or not a string.
    #[serde(default)]
    pub engine: Engine,
    /// The server's tier. `Unknown` when missing or not a string.
    #[serde(default)]
    pub tier: Tier,
    /// The browser path, for WEBJS and WPP. `None` when not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub browser: Option<String>,
    /// The platform, for example `linux/x86`. `None` when not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub platform: Option<String>,
    /// The worker that served the request. `None` when it doesn't decode.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub worker: Option<WorkerInfo>,
}

wire_model!(response WahaEnvironment { version, engine, tier, browser, platform, worker });

impl WahaEnvironment {
    /// The parsed version.
    ///
    /// # Errors
    ///
    /// [`VersionError`] when the version is missing or isn't `YYYY.M.BUILD`.
    pub fn waha_version(&self) -> Result<WahaVersion, VersionError> {
        self.version
            .as_deref()
            .map_or(Err(VersionError::NotCalVer), WahaVersion::parse)
    }
}

/// The WAHA worker in `WahaEnvironment.worker`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerInfo {
    /// The worker id.
    pub id: Option<String>,
}

wire_model!(response WorkerInfo { id });

wire_leaf!(Engine, Tier);

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn version(s: &str) -> WahaVersion {
        WahaVersion::parse(s).unwrap_or_else(|e| panic!("{s} should parse: {e}"))
    }

    #[test]
    fn engine_decodes_known_names_and_falls_back_to_unknown() {
        let cases = [
            ("WEBJS", Engine::Webjs),
            ("WPP", Engine::Wpp),
            ("NOWEB", Engine::Noweb),
            ("GOWS", Engine::Gows),
            ("VENOM", Engine::Unknown),
            ("gows", Engine::Unknown),
            ("", Engine::Unknown),
        ];
        for (name, expected) in cases {
            let decoded = serde_json::from_value::<Engine>(serde_json::json!(name));
            assert_eq!(decoded.ok(), Some(expected), "{name:?}");
        }
    }

    #[test]
    fn tier_decodes_known_names_and_falls_back_to_unknown() {
        let cases = [
            ("CORE", Tier::Core),
            ("PLUS", Tier::Plus),
            ("ENTERPRISE", Tier::Unknown),
        ];
        for (name, expected) in cases {
            let decoded = serde_json::from_value::<Tier>(serde_json::json!(name));
            assert_eq!(decoded.ok(), Some(expected), "{name:?}");
        }
    }

    /// AC5.
    #[test]
    fn waha_version_compares_numerically() {
        assert!(version("2026.10.1") > version("2026.9.2"));
        assert!(version("2026.4.3") > version("2026.3.10"));
        assert!(version("2027.1.0") > version("2026.12.99"));
        assert!(version("2026.10.2") > version("2026.10.1"));
        assert!(version("2026.3.1") < version("2026.10.1"));
        assert_eq!(version("2026.03.1"), version("2026.3.1"));
        assert_eq!(version("2026.3.1"), WahaVersion::V2026_3_1);
        assert!(version("2026.10.1") >= WahaVersion::V2026_6_1);
        assert!(version("2026.2.9") < WahaVersion::V2026_3_1);
        let mut sorted = [
            version("2026.10.1"),
            version("2023.10.12"),
            version("2026.9.2"),
        ];
        sorted.sort();
        let strings: Vec<_> = sorted.iter().map(WahaVersion::as_str).collect();
        assert_eq!(strings, ["2023.10.12", "2026.9.2", "2026.10.1"]);
    }

    /// AC5.
    #[test]
    fn waha_version_rejects_latest_and_malformed_strings() {
        for bad in [
            "latest",
            "",
            "2026",
            "2026.10",
            "2026.10.1.2",
            "v2026.10.1",
            "2026.10.1-beta",
            "2026.+10.1",
            "2026..1",
            " 2026.10.1",
            "2026.10.1 ",
            "2026.10.x",
            "2026.-1.1",
            "99999999999.1.1",
        ] {
            assert_eq!(
                WahaVersion::parse(bad),
                Err(VersionError::NotCalVer),
                "{bad:?}"
            );
            assert_eq!(
                bad.parse::<WahaVersion>(),
                Err(VersionError::NotCalVer),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn waha_version_keeps_the_original_string() {
        let v = version("2026.03.1");
        assert_eq!(v.as_str(), "2026.03.1");
        assert_eq!(v.to_string(), "2026.03.1");
        assert_eq!((v.year(), v.month(), v.build()), (2026, 3, 1));
    }

    #[test]
    fn waha_version_constants_match_their_strings() {
        let constants = [
            (WahaVersion::V2024_9_1, "2024.9.1"),
            (WahaVersion::V2025_4_2, "2025.4.2"),
            (WahaVersion::V2026_3_1, "2026.3.1"),
            (WahaVersion::V2026_4_3, "2026.4.3"),
            (WahaVersion::V2026_6_1, "2026.6.1"),
            (WahaVersion::V2026_7_1, "2026.7.1"),
            (WahaVersion::V2026_8_1, "2026.8.1"),
            (WahaVersion::V2026_8_2, "2026.8.2"),
            (WahaVersion::V2026_10_1, "2026.10.1"),
        ];
        for (constant, text) in &constants {
            assert_eq!(*constant, version(text));
            assert_eq!(constant.as_str(), *text);
        }
        for pair in constants.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{} < {}", pair[0].1, pair[1].1);
        }
    }

    proptest! {
        #[test]
        fn prop_waha_version_order_matches_numeric_tuple(
            a in (0u32..3000, 0u32..20, 0u32..200),
            b in (0u32..3000, 0u32..20, 0u32..200),
            pad in any::<bool>(),
        ) {
            let text = |(y, m, n): (u32, u32, u32)| {
                if pad { format!("{y}.{m:02}.{n}") } else { format!("{y}.{m}.{n}") }
            };
            let (va, vb) = (WahaVersion::parse(&text(a)), WahaVersion::parse(&text(b)));
            prop_assert!(va.is_ok() && vb.is_ok());
            let (va, vb) = (va.unwrap_or(WahaVersion::V2026_3_1), vb.unwrap_or(WahaVersion::V2026_3_1));
            prop_assert_eq!(va.cmp(&vb), a.cmp(&b));
            prop_assert_eq!(va == vb, a == b);
            prop_assert_eq!(va.to_string(), text(a));
        }
    }

    /// Review finding: `environment` is on every envelope, so a missing
    /// version or an odd worker must not fail it.
    #[test]
    fn waha_environment_survives_a_missing_version_and_an_odd_worker() {
        let env: WahaEnvironment = serde_json::from_value(serde_json::json!({
            "engine": "GOWS", "tier": "CORE", "worker": { "id": 1 }
        }))
        .expect("environment without a version decodes");
        assert_eq!(
            (env.engine, env.tier, env.worker.clone()),
            (Engine::Gows, Tier::Core, None)
        );
        assert_eq!(env.waha_version(), Err(VersionError::NotCalVer));
        let null_version: WahaEnvironment =
            serde_json::from_value(serde_json::json!({ "version": null, "engine": "WEBJS" }))
                .expect("environment with a null version decodes");
        assert_eq!(null_version.waha_version(), Err(VersionError::NotCalVer));
        assert_eq!(null_version.tier, Tier::Unknown);
    }

    /// Review finding: a non-string engine or tier (research sessions §4.1
    /// has `"engine": {"engine": "NOWEB"}` on session info) gives `Unknown`
    /// instead of failing the envelope.
    #[test]
    fn engine_and_tier_of_any_other_json_type_decode_to_unknown() {
        for value in [
            serde_json::json!({ "engine": "NOWEB" }),
            serde_json::json!(5),
            serde_json::json!(true),
            serde_json::json!(["GOWS"]),
            serde_json::json!(null),
        ] {
            let engine = serde_json::from_value::<Engine>(value.clone());
            assert_eq!(engine.ok(), Some(Engine::Unknown), "{value}");
            let tier = serde_json::from_value::<Tier>(value.clone());
            assert_eq!(tier.ok(), Some(Tier::Unknown), "{value}");
        }
    }

    /// Review finding: `environment` is on every envelope, so odd value
    /// types must not fail it.
    #[test]
    fn waha_environment_survives_non_string_fields() {
        let env: WahaEnvironment = serde_json::from_value(serde_json::json!({
            "version": "2026.10.1", "engine": { "engine": "NOWEB" }, "tier": 1,
            "browser": { "path": "/usr/bin/chromium" }, "platform": 64
        }))
        .expect("environment with odd value types decodes");
        assert_eq!(
            (env.engine, env.tier, env.browser, env.platform),
            (Engine::Unknown, Tier::Unknown, None, None)
        );
        assert_eq!(env.version.as_deref(), Some("2026.10.1"));
    }

    /// Review finding: a non-string `version` failed the whole environment,
    /// which is on every envelope. It gives `None`, so the version is
    /// unknown, and the other fields are kept.
    #[test]
    fn waha_environment_survives_a_non_string_version() {
        for version in [
            serde_json::json!(2026),
            serde_json::json!(2026.1),
            serde_json::json!(["2026.10.1"]),
            serde_json::json!({ "major": 2026 }),
            serde_json::json!(true),
        ] {
            let env = serde_json::from_value::<WahaEnvironment>(serde_json::json!({
                "version": version, "engine": "GOWS", "tier": "CORE"
            }));
            let env = env.map(|env| (env.waha_version(), env.version, env.engine));
            assert_eq!(
                env.ok(),
                Some((Err(VersionError::NotCalVer), None, Engine::Gows)),
                "{version}"
            );
        }
    }

    #[test]
    fn waha_environment_decodes_research_examples() {
        // receiving §2 / sessions §4.10, as in the fixtures (worker, null browser).
        let full: WahaEnvironment = serde_json::from_str(
            r#"{"version":"2026.10.1","engine":"GOWS","tier":"CORE","browser":null,
                "platform":"linux/x86","worker":{"id":"waha"}}"#,
        )
        .expect("research §4.10 decodes");
        assert_eq!(
            full,
            WahaEnvironment {
                version: Some("2026.10.1".to_owned()),
                engine: Engine::Gows,
                tier: Tier::Core,
                browser: None,
                platform: Some("linux/x86".to_owned()),
                worker: Some(WorkerInfo {
                    id: Some("waha".to_owned())
                }),
            }
        );
        assert_eq!(full.waha_version(), Ok(version("2026.10.1")));

        // sessions §4.11: the 2023 envelope has only version, engine and tier.
        let old: WahaEnvironment =
            serde_json::from_str(r#"{"version":"2023.10.12","engine":"WEBJS","tier":"CORE"}"#)
                .expect("research §4.11 decodes");
        assert_eq!(
            (old.engine, old.tier, old.browser, old.worker),
            (Engine::Webjs, Tier::Core, None, None)
        );

        // channels §3.5, with a browser path.
        let channels: WahaEnvironment = serde_json::from_str(
            r#"{"version":"2024.7.4","engine":"NOWEB","tier":"CORE","browser":"/usr/bin/chromium"}"#,
        )
        .expect("research channels §3.5 decodes");
        assert_eq!(channels.browser.as_deref(), Some("/usr/bin/chromium"));

        // An unknown engine and tier, an extra field and a version that isn't CalVer.
        let newer: WahaEnvironment = serde_json::from_str(
            r#"{"version":"latest","engine":"NEWENGINE","tier":"GOLD","gpu":true,"worker":{"id":"w","zone":"eu"}}"#,
        )
        .expect("unknown values decode");
        assert_eq!((newer.engine, newer.tier), (Engine::Unknown, Tier::Unknown));
        assert_eq!(newer.waha_version(), Err(VersionError::NotCalVer));
    }
}
