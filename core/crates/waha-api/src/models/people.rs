//! Models of the people and picture endpoints (spec M1-06; research contacts
//! §3 and §4).

use serde::Deserialize;

/// Whether a phone number is on WhatsApp.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NumberStatus {
    /// Whether the number is on WhatsApp.
    #[serde(skip)]
    pub number_exists: bool,
    /// The chat id to use for the number.
    #[serde(skip)]
    pub chat_id: Option<String>,
    /// The phone id.
    #[serde(skip)]
    pub pn: Option<String>,
}

/// A LID and the phone id of the same person.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LidPair {
    /// The hidden id.
    #[serde(skip)]
    pub lid: Option<String>,
    /// The phone id.
    #[serde(skip)]
    pub pn: Option<String>,
}

/// A chat's or group's picture.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Picture {
    /// Where to download it.
    #[serde(skip)]
    pub url: Option<String>,
}

/// A contact's picture.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ContactPicture {
    /// Where to download it.
    #[serde(skip)]
    pub profile_picture_url: Option<String>,
}

/// What contacts are sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContactsSortBy {
    /// `id`
    Id,
    /// `name`
    Name,
}

/// A sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortOrder {
    /// `asc`
    Asc,
    /// `desc`
    Desc,
}
