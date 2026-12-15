//! The request and response models of the endpoint modules.

use serde::{Deserialize, Deserializer};

pub(crate) mod chat;
pub(crate) mod people;
pub(crate) mod send;
pub(crate) mod session;

/// A field where `null` means the type's default, such as an empty list.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}
