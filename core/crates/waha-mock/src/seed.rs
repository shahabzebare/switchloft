//! The built-in seed (R7): sessions `default` (WORKING) and `sales` (STOPPED),
//! and three chats in `default`: English, Arabic and a group.
//!
//! Ids follow the docs' style (`11111111111@c.us`), never real-looking numbers.

/// The seeded WORKING session.
pub const SESSION: &str = "default";
/// The seeded STOPPED session.
pub const STOPPED_SESSION: &str = "sales";
/// The account logged in to [`SESSION`].
pub const ME: &str = "11111111111@c.us";
/// A direct chat in English.
pub const ENGLISH_CHAT: &str = "22222222222@c.us";
/// A direct chat in Arabic.
pub const ARABIC_CHAT: &str = "33333333333@c.us";
/// A group chat.
pub const GROUP_CHAT: &str = "120363000000000001@g.us";
