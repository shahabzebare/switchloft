//! The people and picture endpoints against wiremock (spec M1-06, R6 and
//! R7). Payloads follow the examples of research contacts §4.

mod support;

use serde_json::{Value, json};
use support::{Sent, Server, chat};
use waha_api::{ContactPicture, ContactsSortBy, LidPair, NumberStatus, Picture, SortOrder};
use waha_types::{GroupParticipant, GroupRole};
use wiremock::ResponseTemplate;

async fn answering(body: Value) -> Server {
    Server::answering(ResponseTemplate::new(200).set_body_json(body)).await
}

fn get(target: &str) -> Sent {
    Sent::new("GET", target, None)
}

fn text(text: &str) -> Option<String> {
    Some(text.to_owned())
}

// ---- R6: contacts ---------------------------------------------------------------

#[tokio::test]
async fn check_exists_sends_phone_and_session_and_decodes_the_lid_chat() {
    let server = answering(json!({
        "numberExists": true, "chatId": "23423462304912@lid", "pn": "123123123@c.us"
    }))
    .await;
    let status = server.client.check_exists("default", "123123123").await;
    assert_eq!(
        status.expect("decodes"),
        NumberStatus {
            number_exists: true,
            chat_id: text("23423462304912@lid"),
            pn: text("123123123@c.us"),
        }
    );
    assert_eq!(
        server.requests().await,
        [get(
            "/api/contacts/check-exists?phone=123123123&session=default"
        )]
    );
}

/// AC5: `chatId` is missing when the number isn't on WhatsApp, and `pn` is
/// missing before 2026.8.1 or null when only a LID is known.
#[tokio::test]
async fn check_exists_decodes_without_a_chat_id() {
    for body in [
        json!({ "numberExists": false }),
        json!({ "numberExists": false, "chatId": null, "pn": null }),
    ] {
        let server = answering(body).await;
        let status = server.client.check_exists("default", "123123123").await;
        assert_eq!(
            status.expect("decodes"),
            NumberStatus {
                number_exists: false,
                chat_id: None,
                pn: None,
            }
        );
    }
}

#[tokio::test]
async fn contacts_all_sends_the_page_and_the_sorting_when_set() {
    let contacts = json!([{ "id": "11231231231@c.us", "name": "Contact Name", "extra": [1] }]);
    let server = answering(contacts.clone()).await;
    let client = &server.client;
    let plain = client.contacts_all("default", 200, 0, None, None).await;
    assert_eq!(Value::from(plain.expect("decodes")), contacts);
    for (by, order) in [
        (ContactsSortBy::Name, SortOrder::Asc),
        (ContactsSortBy::Id, SortOrder::Desc),
    ] {
        client
            .contacts_all("my session", 100, 200, Some(by), Some(order))
            .await
            .expect("decodes");
    }
    assert_eq!(
        server.requests().await,
        [
            get("/api/contacts/all?session=default&limit=200&offset=0"),
            get(
                "/api/contacts/all?session=my+session&limit=100&offset=200&sortBy=name&sortOrder=asc"
            ),
            get(
                "/api/contacts/all?session=my+session&limit=100&offset=200&sortBy=id&sortOrder=desc"
            ),
        ]
    );
}

// ---- R6: LIDs -------------------------------------------------------------------

#[tokio::test]
async fn lids_lists_a_page_of_pairs() {
    let server = answering(json!([
        { "lid": "123@lid", "pn": "456@c.us" },
        { "lid": "124@lid", "pn": null }
    ]))
    .await;
    let pairs = server.client.lids("default", 100, 300).await;
    assert_eq!(
        pairs.expect("decodes"),
        [
            LidPair {
                lid: text("123@lid"),
                pn: text("456@c.us"),
            },
            LidPair {
                lid: text("124@lid"),
                pn: None,
            },
        ]
    );
    assert_eq!(
        server.requests().await,
        [get("/api/default/lids?limit=100&offset=300")]
    );
}

#[tokio::test]
async fn lids_count_returns_the_count() {
    let server = answering(json!({ "count": 123 })).await;
    let count = server.client.lids_count("default").await;
    assert_eq!(count.expect("decodes"), 123);
    assert_eq!(server.requests().await, [get("/api/default/lids/count")]);
}

#[tokio::test]
async fn lid_to_pn_looks_up_the_lid() {
    let server = answering(json!({ "lid": "123@lid", "pn": null })).await;
    let pair = server.client.lid_to_pn("default", &chat("123@lid")).await;
    assert_eq!(
        pair.expect("decodes"),
        LidPair {
            lid: text("123@lid"),
            pn: None,
        }
    );
    assert_eq!(
        server.requests().await,
        [get("/api/default/lids/123%40lid")]
    );
}

#[tokio::test]
async fn pn_to_lid_looks_up_the_phone_number() {
    let server = answering(json!({ "lid": "123@lid", "pn": "456@c.us" })).await;
    let pair = server.client.pn_to_lid("default", &chat("456@c.us")).await;
    assert_eq!(
        pair.expect("decodes"),
        LidPair {
            lid: text("123@lid"),
            pn: text("456@c.us"),
        }
    );
    assert_eq!(
        server.requests().await,
        [get("/api/default/lids/pn/456%40c.us")]
    );
}

// ---- R6: groups -----------------------------------------------------------------

/// The shape is engine-specific (research contacts §3.4): an array or an
/// object comes back as it is.
#[tokio::test]
async fn groups_excludes_participants_and_returns_the_raw_list() {
    for body in [
        json!([{ "id": "123@g.us", "subject": "Team" }]),
        json!({ "123@g.us": { "id": "123@g.us", "subject": "Team" } }),
    ] {
        let server = answering(body.clone()).await;
        let groups = server.client.groups("default", 50, 100).await;
        assert_eq!(groups.expect("decodes"), body);
        assert_eq!(
            server.requests().await,
            [get(
                "/api/default/groups?exclude=participants&limit=50&offset=100"
            )]
        );
    }
}

#[tokio::test]
async fn group_returns_the_raw_group() {
    let body = json!({ "id": "123@g.us", "JID": "123@g.us", "Name": "Team" });
    let server = answering(body.clone()).await;
    let group = server.client.group("default", &chat("123@g.us")).await;
    assert_eq!(group.expect("decodes"), body);
    assert_eq!(
        server.requests().await,
        [get("/api/default/groups/123%40g.us")]
    );
}

#[tokio::test]
async fn group_participants_uses_v2_and_decodes_the_members() {
    let server = answering(json!([
        { "id": "123@lid", "pn": "123@c.us", "role": "admin" },
        { "id": "124@lid", "role": "participant" }
    ]))
    .await;
    let members = server
        .client
        .group_participants("default", &chat("123@g.us"))
        .await;
    assert_eq!(
        members.expect("decodes"),
        [
            GroupParticipant {
                id: "123@lid".to_owned(),
                pn: text("123@c.us"),
                role: Some(GroupRole::Admin),
            },
            GroupParticipant {
                id: "124@lid".to_owned(),
                pn: None,
                role: Some(GroupRole::Participant),
            },
        ]
    );
    assert_eq!(
        server.requests().await,
        [get("/api/default/groups/123%40g.us/participants/v2")]
    );
}

// ---- R7: pictures ---------------------------------------------------------------

const PICTURE: &str = "https://pps.whatsapp.net/v/t61.jpg?oe=1";

#[tokio::test]
async fn chat_picture_sends_refresh_and_decodes_the_url() {
    let server = answering(json!({ "url": PICTURE })).await;
    let picture = server
        .client
        .chat_picture("default", &chat("123@c.us"), false)
        .await;
    assert_eq!(picture.expect("decodes"), Picture { url: text(PICTURE) });
    assert_eq!(
        server.requests().await,
        [get("/api/default/chats/123%40c.us/picture?refresh=false")]
    );
}

#[tokio::test]
async fn group_picture_sends_refresh_and_decodes_a_null_url() {
    let server = answering(json!({ "url": null })).await;
    let picture = server
        .client
        .group_picture("default", &chat("123@g.us"), true)
        .await;
    assert_eq!(picture.expect("decodes"), Picture { url: None });
    assert_eq!(
        server.requests().await,
        [get("/api/default/groups/123%40g.us/picture?refresh=true")]
    );
}

#[tokio::test]
async fn contact_picture_sends_contact_session_and_refresh() {
    let server = answering(json!({ "profilePictureURL": PICTURE })).await;
    for refresh in [false, true] {
        let picture = server
            .client
            .contact_picture("default", &chat("123@c.us"), refresh)
            .await;
        assert_eq!(
            picture.expect("decodes"),
            Some(ContactPicture {
                profile_picture_url: text(PICTURE),
            })
        );
    }
    let target = "/api/contacts/profile-picture?contactId=123%40c.us&session=default";
    assert_eq!(
        server.requests().await,
        [
            get(&format!("{target}&refresh=false")),
            get(&format!("{target}&refresh=true")),
        ]
    );
}

/// AC5: privacy can hide a picture; WAHA then answers `null` (research
/// contacts §3.1).
#[tokio::test]
async fn contact_picture_is_none_for_a_null_body() {
    let server = answering(Value::Null).await;
    let picture = server
        .client
        .contact_picture("default", &chat("123@c.us"), false)
        .await;
    assert_eq!(picture.expect("decodes"), None);
}

/// A contact without a picture can also come as an object (research contacts
/// §7, item 2: any picture field can be null).
#[tokio::test]
async fn contact_picture_decodes_a_null_url() {
    let server = answering(json!({ "profilePictureURL": null })).await;
    let picture = server
        .client
        .contact_picture("default", &chat("123@c.us"), false)
        .await;
    assert_eq!(
        picture.expect("decodes"),
        Some(ContactPicture {
            profile_picture_url: None,
        })
    );
}

/// Spec M3-17, R7 (PR #251 review): `refresh=true` makes WAHA ask WhatsApp,
/// which can answer `rate-overlimit`: a picture asked for with it is sent
/// once, never retried. One without it is a `GET` like any other, and is.
#[tokio::test]
async fn a_picture_refresh_is_sent_once_and_a_fetch_is_retried() {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use waha_api::{ClientConfig, RateLimit, RetryPolicy, Url, WahaClient};
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer};

    let mock = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(500))
        .mount(&mock)
        .await;
    let mut config = ClientConfig::new(Url::parse(&mock.uri()).expect("the mock's URL parses"));
    let lots = NonZeroU32::new(10_000).expect("non-zero");
    config.session_rate = RateLimit::new(lots, lots);
    config.retry = RetryPolicy {
        max_retries: 1,
        min_delay: Duration::ZERO,
    };
    let client = WahaClient::new(config).expect("client builds");
    let sent = || async {
        mock.received_requests()
            .await
            .expect("request recording is on")
            .len()
    };
    let (person, group) = (chat("123@c.us"), chat("123@g.us"));

    for refresh in [true, false] {
        let before = sent().await;
        let chat_picture = client.chat_picture("default", &person, refresh).await;
        let group_picture = client.group_picture("default", &group, refresh).await;
        let contact_picture = client.contact_picture("default", &person, refresh).await;
        assert!(chat_picture.is_err() && group_picture.is_err() && contact_picture.is_err());
        let each = if refresh { 1 } else { 2 };
        assert_eq!(sent().await - before, 3 * each, "refresh={refresh}");
    }
}
