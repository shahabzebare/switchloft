//! The user's settings: a JSON value for each key.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, SettingDto};

/// Every setting that was stored. One that was never stored isn't there.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn get_settings() -> Result<Vec<SettingDto>, BridgeError> {
    BRIDGE.core()?.get_settings().await
}

/// Stores a setting, over any value before.
///
/// # Errors
/// `InvalidInput` when the value isn't JSON, or when the core keeps a value of
/// its own under this key.
pub async fn set_setting(key: String, value_json: String) -> Result<(), BridgeError> {
    BRIDGE.core()?.set_setting(key, value_json).await
}
