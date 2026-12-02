//! Lenient field decoders for the payloads. Each one is used with
//! `#[serde(default, deserialize_with = "…")]`, so a missing field also
//! works. They copy the private helpers in `waha_types::de`.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value};

/// An optional value whose wrong type gives `None` instead of failing the
/// payload.
pub(crate) fn lenient_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).ok())
}

/// A list or text where `null` means empty. Go writes an empty slice as
/// `null`, so GOWS payloads can carry `null` lists.
pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// An optional integer, such as Unix seconds: a float is rounded down, and
/// anything else that isn't a number in range gives `None`.
pub(crate) fn lenient_int<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Number(number) => whole_number(&number),
        _ => None,
    })
}

/// Seconds, whole or fractional, as whole milliseconds (a fraction below a
/// millisecond is rounded to the nearest). Anything else, or a value out of
/// range, gives `None`.
pub(crate) fn secs_to_ms<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    let Value::Number(number) = Value::deserialize(deserializer)? else {
        return Ok(None);
    };
    if let Some(whole) = number.as_i64() {
        return Ok(whole.checked_mul(1000));
    }
    let Some(ms) = number.as_f64().map(|secs| (secs * 1000.0).round()) else {
        return Ok(None);
    };
    // `i64::MAX as f64` rounds up to 2^63, so `<` keeps the cast in range.
    Ok((ms.is_finite() && ms >= i64::MIN as f64 && ms < i64::MAX as f64).then_some(ms as i64))
}

/// A number kept exactly as sent; anything else gives `None`.
pub(crate) fn raw_number<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Number>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Number(number) => Some(number),
        _ => None,
    })
}

/// The number as an `i64`, rounding a float down; `None` when out of range.
pub(crate) fn whole_number(number: &Number) -> Option<i64> {
    if let Some(whole) = number.as_i64() {
        return Some(whole);
    }
    let floor = number.as_f64().map(f64::floor)?;
    // `i64::MAX as f64` rounds up to 2^63, so `<` keeps the cast in range.
    (floor >= i64::MIN as f64 && floor < i64::MAX as f64).then_some(floor as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Deserialize)]
    struct Fields {
        #[serde(default, deserialize_with = "secs_to_ms")]
        ms: Option<i64>,
        #[serde(default, deserialize_with = "lenient_int")]
        int: Option<i64>,
        #[serde(default, deserialize_with = "raw_number")]
        raw: Option<Number>,
        #[serde(default, deserialize_with = "null_as_default")]
        list: Vec<String>,
    }

    fn fields(value: Value) -> Fields {
        serde_json::from_value(value).unwrap_or_else(|e| panic!("decodes: {e}"))
    }

    #[test]
    fn seconds_become_milliseconds() {
        assert_eq!(
            fields(json!({ "ms": 1_710_481_111.853 })).ms,
            Some(1_710_481_111_853)
        );
        assert_eq!(
            fields(json!({ "ms": 1_767_225_645.853 })).ms,
            Some(1_767_225_645_853)
        );
        assert_eq!(
            fields(json!({ "ms": 1_721_374_000 })).ms,
            Some(1_721_374_000_000)
        );
        assert_eq!(fields(json!({ "ms": "1" })).ms, None);
        assert_eq!(fields(json!({ "ms": i64::MAX })).ms, None);
        assert_eq!(fields(json!({ "ms": 1e300 })).ms, None);
        assert_eq!(fields(json!({})).ms, None);
    }

    #[test]
    fn lenient_fields_never_fail() {
        let odd = fields(json!({ "int": "x", "raw": [1], "list": null }));
        assert_eq!((odd.int, odd.raw, odd.list.len()), (None, None, 0));
        let good = fields(json!({ "int": 1.9, "raw": 1_692_861_427, "list": ["a"] }));
        assert_eq!(good.int, Some(1));
        assert_eq!(
            good.raw.map(|n| n.to_string()).as_deref(),
            Some("1692861427")
        );
        assert_eq!(good.list, ["a"]);
    }
}
