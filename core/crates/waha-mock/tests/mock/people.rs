//! People endpoints: pictures, groups, contacts, LIDs and check-exists, with
//! their `null` answers, against the R9 seed (M3-02: R4, R9, AC3).

use serde_json::{Value, json};
use waha_mock::MockError;
use waha_mock::seed::{
    ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, LID_CHAT, ME, ME_LID, MEMBER, MEMBER_LID, SESSION,
    UNKNOWN_LID,
};

use crate::common::{ENGINES, KEY, encoded, get, get_bytes, keys, start, start_engine};

fn chat_picture(chat: &str, query: &str) -> String {
    format!("/api/{SESSION}/chats/{}/picture?{query}", encoded(chat))
}

#[tokio::test]
async fn chat_picture_is_a_foreign_url_or_null() {
    let mock = start().await;
    let foreign = mock.start_foreign_origin().await.expect("it starts");
    for chat in [ENGLISH_CHAT, LID_CHAT, GROUP_CHAT] {
        for query in ["", "refresh=true", "refresh=false"] {
            let (status, body) = get(&mock, &chat_picture(chat, query)).await;
            assert_eq!(status, 200, "{chat} {query}");
            assert_eq!(keys(&body), ["url"]);
            let url = body["url"].as_str().expect("a URL");
            assert!(url.starts_with(foreign.base_url()), "{url}");
        }
    }
    let (status, body) = get(&mock, &chat_picture(ARABIC_CHAT, "")).await;
    assert_eq!((status.as_u16(), body), (200, json!({ "url": null })));
    let (status, _) = get(
        &mock,
        &format!("/api/nobody/chats/{}/picture", encoded(ENGLISH_CHAT)),
    )
    .await;
    assert_eq!(status, 404, "unknown session");
}

#[tokio::test]
async fn contact_profile_picture_is_a_foreign_url_or_null() {
    let mock = start().await;
    let foreign = mock.start_foreign_origin().await.expect("it starts");
    let path = |contact: &str, rest: &str| {
        format!("/api/contacts/profile-picture?contactId={contact}{rest}")
    };
    for contact in [encoded(ENGLISH_CHAT), "22222222222".to_owned()] {
        let (status, body) = get(&mock, &path(&contact, "&session=default&refresh=true")).await;
        assert_eq!(status, 200, "{contact}");
        assert_eq!(keys(&body), ["profilePictureURL"]);
        let url = body["profilePictureURL"].as_str().expect("a URL");
        assert!(url.starts_with(foreign.base_url()), "{url}");
    }
    let (status, body) = get(&mock, &path("33333333333", "&session=default")).await;
    assert_eq!(
        (status.as_u16(), body),
        (200, json!({ "profilePictureURL": null }))
    );
    assert_eq!(
        get(&mock, &path("33333333333", "")).await.0,
        400,
        "no session"
    );
    assert_eq!(
        get(&mock, &path("33333333333", "&session=nobody")).await.0,
        404
    );
    let (status, _) = get(&mock, "/api/contacts/profile-picture?session=default").await;
    assert_eq!(status, 400, "no contactId");
}

#[tokio::test]
async fn group_picture_is_a_foreign_url_or_null() {
    let mock = start().await;
    let path = |group: &str| {
        format!(
            "/api/{SESSION}/groups/{}/picture?refresh=true",
            encoded(group)
        )
    };
    let (status, body) = get(&mock, &path(GROUP_CHAT)).await;
    assert_eq!(status, 200);
    assert!(body["url"].is_string(), "{body}");
    let (status, body) = get(&mock, &path("120363999999999999@g.us")).await;
    assert_eq!((status.as_u16(), body), (200, json!({ "url": null })));
}

#[tokio::test]
async fn a_picture_url_downloads_from_the_foreign_origin_without_a_key() {
    let mock = start().await;
    let (_, body) = get(&mock, &chat_picture(ENGLISH_CHAT, "")).await;
    let url = body["url"].as_str().expect("a URL");
    let fetched = get_bytes(url, None).await;
    assert_eq!(fetched.status, 200);
    assert_eq!(fetched.content_type.as_deref(), Some("image/jpeg"));
    let foreign = mock.start_foreign_origin().await.expect("running");
    assert_eq!(foreign.request_count(), 1);
    assert!(!foreign.saw_api_key());
}

fn group_path(group: &str, rest: &str) -> String {
    format!("/api/{SESSION}/groups/{}{rest}", encoded(group))
}

#[tokio::test]
async fn group_info_has_the_group_info_shape() {
    for engine in ENGINES {
        let mock = start_engine(engine).await;
        let (status, group) = get(&mock, &group_path(GROUP_CHAT, "")).await;
        assert_eq!(status, 200, "{engine}");
        assert_eq!(
            keys(&group),
            [
                "description",
                "id",
                "invite",
                "membersCanAddNewMember",
                "membersCanSendMessages",
                "newMembersApprovalRequired",
                "participants",
                "subject",
            ],
            "{engine}"
        );
        assert_eq!(group["id"], GROUP_CHAT);
        assert_eq!(group["subject"], "Switchloft Team");
        for flag in [
            "membersCanAddNewMember",
            "membersCanSendMessages",
            "newMembersApprovalRequired",
        ] {
            assert!(group[flag].is_boolean(), "{engine}: {flag}");
        }
        assert_eq!(group["participants"].as_array().map(Vec::len), Some(4));
    }
}

#[tokio::test]
async fn participants_v2_lists_lid_participants_with_pn_and_role() {
    let mock = start().await;
    let (status, participants) = get(&mock, &group_path(GROUP_CHAT, "/participants/v2")).await;
    assert_eq!(status, 200);
    let expected = json!([
        { "id": ME_LID, "pn": ME, "role": "superadmin" },
        { "id": LID_CHAT, "pn": ENGLISH_CHAT, "role": "admin" },
        { "id": MEMBER_LID, "pn": MEMBER, "role": "participant" },
        { "id": UNKNOWN_LID, "role": "participant" },
    ]);
    assert_eq!(participants, expected);
    let (_, group) = get(&mock, &group_path(GROUP_CHAT, "")).await;
    assert_eq!(
        group["participants"], expected,
        "the same list in GroupInfo"
    );
}

#[tokio::test]
async fn an_unknown_group_is_404() {
    let mock = start().await;
    for rest in ["", "/participants/v2"] {
        let (status, body) = get(&mock, &group_path("120363999999999999@g.us", rest)).await;
        assert_eq!(status, 404, "{rest}");
        assert_eq!(body["statusCode"], 404);
        let path = format!("/api/nobody/groups/{}{rest}", encoded(GROUP_CHAT));
        assert_eq!(get(&mock, &path).await.0, 404, "unknown session");
    }
}

fn contact_ids(contacts: &Value) -> Vec<&str> {
    contacts
        .as_array()
        .expect("a list")
        .iter()
        .map(|contact| contact["id"].as_str().expect("an id"))
        .collect()
}

#[tokio::test]
async fn contacts_all_pages_and_sorts() {
    let mock = start().await;
    let all = |query: &str| format!("/api/contacts/all?session={SESSION}{query}");
    let (status, contacts) = get(&mock, &all("")).await;
    assert_eq!(status, 200);
    let by_id = [MEMBER_LID, ME, GROUP_CHAT, ENGLISH_CHAT, ARABIC_CHAT];
    assert_eq!(contact_ids(&contacts), by_id, "id order by default");
    for contact in contacts.as_array().expect("a list") {
        assert_eq!(
            keys(contact),
            [
                "id",
                "isBlocked",
                "isGroup",
                "isMe",
                "isMyContact",
                "isWAContact",
                "name",
                "number",
                "pushname",
                "shortName",
            ]
        );
    }

    let (_, first) = get(&mock, &all("&limit=2")).await;
    assert_eq!(contact_ids(&first), by_id[..2]);
    let (_, second) = get(&mock, &all("&limit=2&offset=2")).await;
    assert_eq!(contact_ids(&second), by_id[2..4]);
    let (_, last) = get(&mock, &all("&limit=2&offset=4")).await;
    assert_eq!(contact_ids(&last), by_id[4..]);

    let (_, desc) = get(&mock, &all("&sortBy=id&sortOrder=desc")).await;
    let mut reversed = by_id;
    reversed.reverse();
    assert_eq!(contact_ids(&desc), reversed);

    // Names sort A→Z with `asc`; contacts without a name come last, by id.
    let (_, by_name) = get(&mock, &all("&sortBy=name&sortOrder=asc")).await;
    assert_eq!(
        contact_ids(&by_name),
        [ENGLISH_CHAT, GROUP_CHAT, ARABIC_CHAT, MEMBER_LID, ME]
    );
    let (_, by_name_desc) = get(&mock, &all("&sortBy=name&sortOrder=desc")).await;
    assert_eq!(
        contact_ids(&by_name_desc),
        [ARABIC_CHAT, GROUP_CHAT, ENGLISH_CHAT, MEMBER_LID, ME]
    );

    for bad in ["&sortBy=phone", "&sortOrder=up", "&limit=x"] {
        assert_eq!(get(&mock, &all(bad)).await.0, 400, "{bad}");
    }
}

#[tokio::test]
async fn contacts_all_needs_a_known_session() {
    let mock = start().await;
    let (status, body) = get(&mock, "/api/contacts/all").await;
    assert_eq!(status, 400);
    assert_eq!(body["statusCode"], 400);
    assert_eq!(get(&mock, "/api/contacts/all?session=nobody").await.0, 404);
}

fn pair(lid: &str, pn: &str) -> Value {
    json!({ "lid": lid, "pn": pn })
}

#[tokio::test]
async fn lids_page_with_limit_and_offset() {
    let mock = start().await;
    let (status, lids) = get(&mock, &format!("/api/{SESSION}/lids")).await;
    assert_eq!(status, 200);
    assert_eq!(
        lids,
        json!([
            pair(ME_LID, ME),
            pair(LID_CHAT, ENGLISH_CHAT),
            pair(MEMBER_LID, MEMBER)
        ])
    );
    let (_, middle) = get(&mock, &format!("/api/{SESSION}/lids?limit=1&offset=1")).await;
    assert_eq!(middle, json!([pair(LID_CHAT, ENGLISH_CHAT)]));
    let (_, past_the_end) = get(&mock, &format!("/api/{SESSION}/lids?offset=3")).await;
    assert_eq!(past_the_end, json!([]));
    assert_eq!(get(&mock, "/api/nobody/lids").await.0, 404);
}

#[tokio::test]
async fn lid_paging_defaults_to_100() {
    let mock = start().await;
    let pairs: Vec<(String, String)> = (0..150)
        .map(|n| {
            (
                format!("2000000000{n:05}@lid"),
                format!("666666{n:05}@c.us"),
            )
        })
        .collect();
    mock.add_lid_pairs(SESSION, pairs)
        .expect("the session exists");
    let (_, first) = get(&mock, &format!("/api/{SESSION}/lids")).await;
    assert_eq!(first.as_array().map(Vec::len), Some(100));
    let (_, second) = get(&mock, &format!("/api/{SESSION}/lids?offset=100")).await;
    assert_eq!(
        second.as_array().map(Vec::len),
        Some(53),
        "150 added + 3 seeded"
    );
    let (_, found) = get(&mock, &format!("/api/{SESSION}/lids/200000000000149")).await;
    assert_eq!(found, pair("200000000000149@lid", "66666600149@c.us"));
    assert_eq!(
        mock.add_lid_pairs("nobody", Vec::new()),
        Err(MockError::UnknownSession("nobody".to_owned()))
    );
}

#[tokio::test]
async fn added_contacts_are_listed_and_paged() {
    let mock = start().await;
    let contacts: Vec<Value> = (0..450)
        .map(|n| json!({ "id": format!("777777{n:05}@c.us"), "name": format!("Contact {n:03}") }))
        .collect();
    mock.add_contacts(SESSION, contacts)
        .expect("the session exists");
    let page =
        |offset: usize| format!("/api/contacts/all?session={SESSION}&limit=200&offset={offset}");
    let mut total = 0;
    for offset in [0, 200, 400] {
        let (_, contacts) = get(&mock, &page(offset)).await;
        total += contacts.as_array().map_or(0, Vec::len);
    }
    assert_eq!(total, 455, "450 added + 5 seeded");
    assert_eq!(
        mock.add_contacts("nobody", Vec::new()),
        Err(MockError::UnknownSession("nobody".to_owned()))
    );
}

#[tokio::test]
async fn lid_to_pn_and_pn_to_lid_resolve_known_pairs() {
    let mock = start().await;
    for lid in [encoded(LID_CHAT), "100000000000022".to_owned()] {
        let (status, body) = get(&mock, &format!("/api/{SESSION}/lids/{lid}")).await;
        assert_eq!(status, 200, "{lid}");
        assert_eq!(body, pair(LID_CHAT, ENGLISH_CHAT), "{lid}");
    }
    for pn in [encoded(ENGLISH_CHAT), "22222222222".to_owned()] {
        let (status, body) = get(&mock, &format!("/api/{SESSION}/lids/pn/{pn}")).await;
        assert_eq!(status, 200, "{pn}");
        assert_eq!(body, pair(LID_CHAT, ENGLISH_CHAT), "{pn}");
    }
}

#[tokio::test]
async fn unknown_lids_and_pns_answer_null() {
    let mock = start().await;
    let (status, body) = get(&mock, &format!("/api/{SESSION}/lids/100000000000777")).await;
    assert_eq!(
        (status.as_u16(), body),
        (200, json!({ "lid": "100000000000777@lid", "pn": null }))
    );
    let (_, body) = get(
        &mock,
        &format!("/api/{SESSION}/lids/{}", encoded(UNKNOWN_LID)),
    )
    .await;
    assert_eq!(body, json!({ "lid": UNKNOWN_LID, "pn": null }));
    let (status, body) = get(&mock, &format!("/api/{SESSION}/lids/pn/77777777777")).await;
    assert_eq!(
        (status.as_u16(), body),
        (200, json!({ "lid": null, "pn": "77777777777@c.us" }))
    );
}

#[tokio::test]
async fn lid_routes_answer_404_for_what_is_not_an_id() {
    let mock = start().await;
    // `/lids/count` is a real WAHA route the mock doesn't serve.
    for path in [
        "lids/count",
        "lids/abc%40lid",
        "lids/pn/abc",
        "lids/pn/1%40g.us",
    ] {
        let (status, body) = get(&mock, &format!("/api/{SESSION}/{path}")).await;
        assert_eq!(status, 404, "{path}");
        assert_eq!(body["statusCode"], 404, "{path}");
    }
}

#[tokio::test]
async fn check_exists_answers_number_exists_chat_id_and_pn() {
    let mock = start().await;
    let check = |phone: &str| format!("/api/contacts/check-exists?phone={phone}&session={SESSION}");
    let (status, body) = get(&mock, &check("22222222222")).await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({ "numberExists": true, "chatId": ENGLISH_CHAT, "pn": ENGLISH_CHAT })
    );
    // Known only by LID: the chat id is the @lid, `pn` carries the phone.
    let (_, body) = get(&mock, &check("44444444444")).await;
    assert_eq!(
        body,
        json!({ "numberExists": true, "chatId": MEMBER_LID, "pn": MEMBER })
    );
    let (_, body) = get(&mock, &check("%2B77777777777")).await;
    assert_eq!(body, json!({ "numberExists": false }));

    assert_eq!(
        get(&mock, "/api/contacts/check-exists?session=default")
            .await
            .0,
        400
    );
    assert_eq!(
        get(&mock, "/api/contacts/check-exists?phone=1").await.0,
        400
    );
    let (status, _) = get(&mock, "/api/contacts/check-exists?phone=1&session=nobody").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn people_endpoints_need_the_key() {
    let mock = start().await;
    for path in [
        format!("/api/contacts/all?session={SESSION}"),
        format!("/api/{SESSION}/lids"),
        format!("/api/{SESSION}/groups/{}", encoded(GROUP_CHAT)),
        format!("/api/contacts/check-exists?phone=1&session={SESSION}"),
    ] {
        let url = format!("{}{path}", mock.base_url());
        assert_eq!(get_bytes(&url, None).await.status, 401, "{path}");
        assert_eq!(get_bytes(&url, Some(KEY)).await.status, 200, "{path}");
    }
}
