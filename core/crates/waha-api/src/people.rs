//! The people and picture endpoints (spec M1-06, R6 and R7; research contacts
//! §3 and §7).

use serde::de::DeserializeOwned;
use serde_json::Value;
use waha_types::{ChatId, GroupParticipant};

use crate::models::people::{
    ContactPicture, ContactsSortBy, LidCount, LidPair, NumberStatus, Picture,
};
use crate::path::segment;
use crate::{ApiError, Scope, SortOrder, WahaClient};

/// The query of one page.
fn page(limit: u32, offset: u32) -> [(&'static str, String); 2] {
    [("limit", limit.to_string()), ("offset", offset.to_string())]
}

/// Contacts, LIDs, groups and pictures.
///
/// On NOWEB, contacts and LIDs need the session's store to be enabled. Every
/// request that reaches WhatsApp marks the session online for 90 s by default,
/// which silences the user's phone. Callers must not poll.
impl WahaClient {
    /// Whether a phone number is on WhatsApp, and which chat id to message:
    /// `GET /api/contacts/check-exists`.
    ///
    /// `phone` is an international number without `+`. Always check a new
    /// Brazilian number: its chat id can differ from the number (research
    /// contacts §7, item 6).
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn check_exists(&self, session: &str, phone: &str) -> Result<NumberStatus, ApiError> {
        let query = [("phone", phone.to_owned()), ("session", session.to_owned())];
        self.get_in_session(session, "/api/contacts/check-exists", &query)
            .await
    }

    /// One page of the session's contacts: `GET /api/contacts/all`.
    ///
    /// The contacts are engine-specific, so they stay raw JSON. WAHA's docs and
    /// its spec disagree on what `desc` means here (research contacts §7,
    /// item 18).
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn contacts_all(
        &self,
        session: &str,
        limit: u32,
        offset: u32,
        sort_by: Option<ContactsSortBy>,
        sort_order: Option<SortOrder>,
    ) -> Result<Vec<Value>, ApiError> {
        let mut query = vec![("session", session.to_owned())];
        query.extend(page(limit, offset));
        query.extend(sort_by.map(|by| ("sortBy", by.as_str().to_owned())));
        query.extend(sort_order.map(|order| ("sortOrder", order.as_str().to_owned())));
        self.get_in_session(session, "/api/contacts/all", &query)
            .await
    }

    /// One page of the known LID and phone id pairs: `GET /api/{s}/lids`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn lids(
        &self,
        session: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<LidPair>, ApiError> {
        let path = format!("/api/{}/lids", segment(session));
        self.get_in_session(session, &path, &page(limit, offset))
            .await
    }

    /// How many LID and phone id pairs are known: `GET /api/{s}/lids/count`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn lids_count(&self, session: &str) -> Result<u64, ApiError> {
        let path = format!("/api/{}/lids/count", segment(session));
        self.get_in_session(session, &path, &[])
            .await
            .map(|LidCount { count }| count)
    }

    /// The phone id behind a [`ChatId::Lid`]: `GET /api/{s}/lids/{lid}`.
    /// [`LidPair::pn`] is `None` when WAHA doesn't know it.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn lid_to_pn(&self, session: &str, lid: &ChatId) -> Result<LidPair, ApiError> {
        let path = format!("/api/{}/lids/{}", segment(session), lid.path_encoded());
        self.get_in_session(session, &path, &[]).await
    }

    /// The LID behind a phone id, a [`ChatId::Contact`]:
    /// `GET /api/{s}/lids/pn/{phoneNumber}`. [`LidPair::lid`] is `None` when
    /// WAHA doesn't know it.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn pn_to_lid(&self, session: &str, pn: &ChatId) -> Result<LidPair, ApiError> {
        let path = format!("/api/{}/lids/pn/{}", segment(session), pn.path_encoded());
        self.get_in_session(session, &path, &[]).await
    }

    /// One page of the session's groups, without their participants:
    /// `GET /api/{s}/groups?exclude=participants`.
    ///
    /// The answer is engine-specific, an array or an object, so it stays raw
    /// JSON.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn groups(&self, session: &str, limit: u32, offset: u32) -> Result<Value, ApiError> {
        let path = format!("/api/{}/groups", segment(session));
        let mut query = vec![("exclude", "participants".to_owned())];
        query.extend(page(limit, offset));
        self.get_in_session(session, &path, &query).await
    }

    /// One group: `GET /api/{s}/groups/{id}`. The answer is engine-specific,
    /// so it stays raw JSON.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn group(&self, session: &str, group: &ChatId) -> Result<Value, ApiError> {
        let path = format!("/api/{}/groups/{}", segment(session), group.path_encoded());
        self.get_in_session(session, &path, &[]).await
    }

    /// The members of a group, in the same shape on every engine:
    /// `GET /api/{s}/groups/{id}/participants/v2`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn group_participants(
        &self,
        session: &str,
        group: &ChatId,
    ) -> Result<Vec<GroupParticipant>, ApiError> {
        let path = format!(
            "/api/{}/groups/{}/participants/v2",
            segment(session),
            group.path_encoded()
        );
        self.get_in_session(session, &path, &[]).await
    }

    /// The picture of a chat: `GET /api/{s}/chats/{chat}/picture`.
    ///
    /// **`refresh = true` skips the server's 24 h cache and can trigger
    /// WhatsApp's `rate-overlimit`.** Pass it only when the user asks for a
    /// new picture, never automatically.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn chat_picture(
        &self,
        session: &str,
        chat: &ChatId,
        refresh: bool,
    ) -> Result<Picture, ApiError> {
        let path = format!(
            "/api/{}/chats/{}/picture",
            segment(session),
            chat.path_encoded()
        );
        self.get_in_session(session, &path, &[("refresh", refresh.to_string())])
            .await
    }

    /// The picture of a contact: `GET /api/contacts/profile-picture`. `None`
    /// when the contact's privacy settings hide it.
    ///
    /// **`refresh = true` skips the server's 24 h cache and can trigger
    /// WhatsApp's `rate-overlimit`.** Pass it only when the user asks for a
    /// new picture, never automatically.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn contact_picture(
        &self,
        session: &str,
        contact: &ChatId,
        refresh: bool,
    ) -> Result<Option<ContactPicture>, ApiError> {
        let query = [
            ("contactId", contact.to_string()),
            ("session", session.to_owned()),
            ("refresh", refresh.to_string()),
        ];
        self.get_in_session(session, "/api/contacts/profile-picture", &query)
            .await
    }

    /// The picture of a group: `GET /api/{s}/groups/{id}/picture`.
    ///
    /// **`refresh = true` skips the server's 24 h cache and can trigger
    /// WhatsApp's `rate-overlimit`.** Pass it only when the user asks for a
    /// new picture, never automatically.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn group_picture(
        &self,
        session: &str,
        group: &ChatId,
        refresh: bool,
    ) -> Result<Picture, ApiError> {
        let path = format!(
            "/api/{}/groups/{}/picture",
            segment(session),
            group.path_encoded()
        );
        self.get_in_session(session, &path, &[("refresh", refresh.to_string())])
            .await
    }

    /// A `GET` in the session's rate-limit scope.
    async fn get_in_session<T: DeserializeOwned>(
        &self,
        session: &str,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        self.get(Scope::Session(session.to_owned()), path, query)
            .await
    }
}
