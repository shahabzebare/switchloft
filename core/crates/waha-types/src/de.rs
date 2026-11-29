//! Lenient field decoders for the wire models. Each one is used with
//! `#[serde(default, deserialize_with = "…")]`, so a missing field also works.

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// An optional nested object whose bad shape gives `None` instead of failing
/// the parent: `me` is on every event, so a malformed `reachoutTimelock` must
/// not lose the whole envelope.
pub(crate) fn lenient_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).ok())
}

/// A list where `null` means empty. Go writes an empty slice as `null`, so
/// GOWS payloads can carry `null` lists.
pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Unix seconds. An integer is taken as is; a float, as in reaction payloads
/// (research receiving §4.4), is rounded down.
pub(crate) fn unix_secs<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let Value::Number(number) = Value::deserialize(deserializer)? else {
        return Err(D::Error::custom("timestamp is not a number"));
    };
    whole_number(&number).ok_or_else(|| D::Error::custom("timestamp is out of range"))
}

/// An optional integer, such as a timestamp in a list entry: a float is
/// rounded down, and anything else that isn't a number in range gives `None`.
pub(crate) fn lenient_int<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Number(number) => whole_number(&number),
        _ => None,
    })
}

/// The number as an `i64`, rounding a float down; `None` when out of range.
fn whole_number(number: &serde_json::Number) -> Option<i64> {
    if let Some(whole) = number.as_i64() {
        return Some(whole);
    }
    let floor = number.as_f64().map(f64::floor)?;
    // `i64::MAX as f64` rounds up to 2^63, so `<` keeps the cast in range.
    (floor >= i64::MIN as f64 && floor < i64::MAX as f64).then_some(floor as i64)
}

/// Text, or a number kept as its decimal text. Anything else gives `None`.
pub(crate) fn string_or_number<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(text) => Some(text),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

/// A flag where anything but `true` (including `null`) means `false`.
pub(crate) fn flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_bool().unwrap_or(false))
}
