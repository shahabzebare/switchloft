//! The people and picture endpoints (spec M1-06, R6 and R7; research contacts
//! §3 and §7).

use reqwest::Method;
use serde_json::Value;
use waha_types::{ChatId, GroupParticipant};

use crate::client::ResponseRule;
use crate::client::endpoint::{Call, Param, endpoints};
use crate::models::people::{
    ContactPicture, ContactsSortBy, LidCount, LidPair, NumberStatus, Picture,
};
use crate::sessions::session_scope;
use crate::{ApiError, EndpointSpec, SortOrder, WahaClient};

// WAHA's document gives contacts, groups and contact pictures no schema.
// Whether a number is on WhatsApp is asked of WhatsApp: it reaches it (spec
// M3-19, R3). So does a picture the user refreshes. Without a refresh, WAHA
// answers from its 24 h cache (research contacts §7, item 3); a picture that
// isn't in it, a new contact's for one, is assumed to be fetched from
// WhatsApp (M3-19, open question). Which pictures WAHA has cached can't be
// told from here, so every picture request counts as reaching WhatsApp. The
// rest is answered from what WAHA has stored (M3-19, open question).
endpoints! {
    CHECK_EXISTS = EndpointSpec::new(Method::GET, "/api/contacts/check-exists")
        .query(&["phone", "session"])
        .response::<NumberStatus>()
        .reaches_whatsapp();
    CONTACTS = EndpointSpec::new(Method::GET, "/api/contacts/all")
        .query(&["session", "limit", "offset", "sortBy", "sortOrder"])
        .response::<Vec<Value>>();
    LIDS = EndpointSpec::new(Method::GET, "/api/{session}/lids")
        .query(&["limit", "offset"])
        .response::<Vec<LidPair>>();
    LIDS_COUNT = EndpointSpec::new(Method::GET, "/api/{session}/lids/count")
        .response::<LidCount>();
    LID = EndpointSpec::new(Method::GET, "/api/{session}/lids/{lid}").response::<LidPair>();
    PN = EndpointSpec::new(Method::GET, "/api/{session}/lids/pn/{phoneNumber}")
        .response::<LidPair>();
    GROUPS = EndpointSpec::new(Method::GET, "/api/{session}/groups")
        .query(&["exclude", "limit", "offset"]);
    GROUP = EndpointSpec::new(Method::GET, "/api/{session}/groups/{id}");
    PARTICIPANTS = EndpointSpec::new(Method::GET, "/api/{session}/groups/{id}/participants/v2")
        .response::<Vec<GroupParticipant>>();
    CHAT_PICTURE = EndpointSpec::new(Method::GET, "/api/{session}/chats/{chatId}/picture")
        .query(&["refresh"])
        .response::<Picture>()
        .reaches_whatsapp();
    CONTACT_PICTURE = EndpointSpec::new(Method::GET, "/api/contacts/profile-picture")
        .query(&["contactId", "session", "refresh"])
        .response::<ContactPicture>()
        .reaches_whatsapp();
    GROUP_PICTURE = EndpointSpec::new(Method::GET, "/api/{session}/groups/{id}/picture")
        .query(&["refresh"])
        .response::<Picture>()
        .reaches_whatsapp();
}

/// The query of one page.
fn page(limit: u32, offset: u32) -> [Param; 2] {
    [("limit", limit.to_string()), ("offset", offset.to_string())]
}

/// A picture request with `refresh=true` makes WAHA ask WhatsApp, which
/// can answer `rate-overlimit`: it is sent once and never retried (spec
/// M3-17, R7). Without it, the `GET` is retried as usual.
fn refreshing(call: Call<'_>, refresh: bool) -> Call<'_> {
    if refresh {
        call.rule(ResponseRule::Once)
    } else {
        call
    }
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
        self.call(&CHECK_EXISTS, session_scope(session), &[])
            .query(query)
            .send()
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
        self.call(&CONTACTS, session_scope(session), &[])
            .query(query)
            .send()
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
        self.call(&LIDS, session_scope(session), &[session])
            .query(page(limit, offset))
            .send()
            .await
    }

    /// How many LID and phone id pairs are known: `GET /api/{s}/lids/count`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn lids_count(&self, session: &str) -> Result<u64, ApiError> {
        self.call(&LIDS_COUNT, session_scope(session), &[session])
            .send()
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
        self.about(&LID, session, lid).send().await
    }

    /// The LID behind a phone id, a [`ChatId::Contact`]:
    /// `GET /api/{s}/lids/pn/{phoneNumber}`. [`LidPair::lid`] is `None` when
    /// WAHA doesn't know it.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn pn_to_lid(&self, session: &str, pn: &ChatId) -> Result<LidPair, ApiError> {
        self.about(&PN, session, pn).send().await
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
        self.call(&GROUPS, session_scope(session), &[session])
            .query([("exclude", "participants".to_owned())])
            .query(page(limit, offset))
            .send()
            .await
    }

    /// One group: `GET /api/{s}/groups/{id}`. The answer is engine-specific,
    /// so it stays raw JSON.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn group(&self, session: &str, group: &ChatId) -> Result<Value, ApiError> {
        self.about(&GROUP, session, group).send().await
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
        self.about(&PARTICIPANTS, session, group).send().await
    }

    /// The picture of a chat: `GET /api/{s}/chats/{chat}/picture`.
    ///
    /// **`refresh = true` skips the server's 24 h cache and can trigger
    /// WhatsApp's `rate-overlimit`.** Pass it only when the user asks for a
    /// new picture, never automatically. With it, the request is sent once
    /// and never retried. Either way, the client's
    /// [`WhatsAppTap`](crate::WhatsAppTap) hears it: a picture that isn't
    /// cached may be fetched from WhatsApp.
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
        refreshing(
            self.about(&CHAT_PICTURE, session, chat)
                .query([("refresh", refresh.to_string())]),
            refresh,
        )
        .send()
        .await
    }

    /// The picture of a contact: `GET /api/contacts/profile-picture`. `None`
    /// when the contact's privacy settings hide it.
    ///
    /// **`refresh = true` skips the server's 24 h cache and can trigger
    /// WhatsApp's `rate-overlimit`.** Pass it only when the user asks for a
    /// new picture, never automatically. With it, the request is sent once
    /// and never retried. Either way, the client's
    /// [`WhatsAppTap`](crate::WhatsAppTap) hears it: a picture that isn't
    /// cached may be fetched from WhatsApp.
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
        refreshing(
            self.call(&CONTACT_PICTURE, session_scope(session), &[])
                .query(query),
            refresh,
        )
        .send()
        .await
    }

    /// The picture of a group: `GET /api/{s}/groups/{id}/picture`.
    ///
    /// **`refresh = true` skips the server's 24 h cache and can trigger
    /// WhatsApp's `rate-overlimit`.** Pass it only when the user asks for a
    /// new picture, never automatically. With it, the request is sent once
    /// and never retried. Either way, the client's
    /// [`WhatsAppTap`](crate::WhatsAppTap) hears it: a picture that isn't
    /// cached may be fetched from WhatsApp.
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
        refreshing(
            self.about(&GROUP_PICTURE, session, group)
                .query([("refresh", refresh.to_string())]),
            refresh,
        )
        .send()
        .await
    }

    /// A request about one chat, person or group of the session.
    fn about(&self, endpoint: &'static EndpointSpec, session: &str, id: &ChatId) -> Call<'_> {
        let values = [session, &id.to_string()];
        self.call(endpoint, session_scope(session), &values)
    }
}
