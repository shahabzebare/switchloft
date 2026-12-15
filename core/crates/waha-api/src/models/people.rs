//! Models of the people and picture endpoints (spec M1-06; research contacts
//! §3 and §4).
//!
//! Ids stay `String`, as in `waha-types`: the core parses them itself, so an id
//! form this build doesn't know never fails a whole response.
//!
//! **Privacy:** [`NumberStatus`] and [`LidPair`] hold phone numbers, and
//! `Debug` prints them. Never log them at `info` or above.

use serde::Deserialize;

/// Whether a phone number is on WhatsApp.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NumberStatus {
    /// Whether the number is on WhatsApp.
    pub number_exists: bool,
    /// The chat id to message, `@c.us` or `@lid`. `None` when the number isn't
    /// on WhatsApp.
    pub chat_id: Option<String>,
    /// The phone id (`@c.us`). `None` when only a LID is known, and on servers
    /// older than 2026.8.1.
    pub pn: Option<String>,
}

/// The hidden id and the phone id of one person. The one that isn't known is
/// `None`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LidPair {
    /// The hidden id, `@lid`.
    pub lid: Option<String>,
    /// The phone id, `@c.us`.
    pub pn: Option<String>,
}

/// The picture of a chat or group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Picture {
    /// Where to download it. `None` when there is none or privacy hides it.
    /// It can be on a foreign host, which must never get the API key.
    pub url: Option<String>,
}

/// The picture of a contact.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ContactPicture {
    /// Where to download it. `None` when there is none or privacy hides it.
    /// It can be on a foreign host, which must never get the API key.
    #[serde(rename = "profilePictureURL")]
    pub profile_picture_url: Option<String>,
}

/// The answer of `GET /api/{s}/lids/count`.
#[derive(Debug, Deserialize)]
pub(crate) struct LidCount {
    pub(crate) count: u64,
}

/// What [`WahaClient::contacts_all`](crate::WahaClient::contacts_all) sorts by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContactsSortBy {
    /// `id`
    Id,
    /// `name`
    Name,
}

impl ContactsSortBy {
    /// The query value.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ContactsSortBy::Id => "id",
            ContactsSortBy::Name => "name",
        }
    }
}

/// A sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortOrder {
    /// `asc`
    Asc,
    /// `desc`
    Desc,
}

impl SortOrder {
    /// The query value.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            SortOrder::Asc => "asc",
            SortOrder::Desc => "desc",
        }
    }
}
