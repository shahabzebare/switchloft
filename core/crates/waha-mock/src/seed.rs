//! The built-in seed (P0-07, R7): sessions `default` (WORKING) and `sales`
//! (STOPPED), and in `default` an English chat, an Arabic chat and a group.
//!
//! For the M3 read path (M3-02, R9) the English chat's contact also has a chat
//! under their `@lid` (a pair `merge` folds into one row), the group's
//! participants are `@lid` ids with `pn` where known, and the session has
//! contacts, LID pairs, pictures and one media download that failed. That is
//! 33 messages in all.
//!
//! Ids follow the docs' style (`11111111111@c.us`), never real-looking numbers.
//! Message ids come from the seeded counter, so they are the same on every run.

use serde_json::{Value, json};
use waha_types::SessionStatus;

use crate::builders::{GroupInfo, Participant, Role};
use crate::clock::{CLOCK_START_MS, Clock};
use crate::state::{Chat, Session};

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
/// A group member besides [`ENGLISH_CHAT`]'s contact. They have no direct
/// chat and are known to the session only by [`MEMBER_LID`].
pub const MEMBER: &str = "44444444444@c.us";
/// [`ME`]'s LID.
pub const ME_LID: &str = "100000000000001@lid";
/// [`ENGLISH_CHAT`]'s LID. The same person also has a chat under this id,
/// so `merge` has a pair to fold into one row (spec M3-02, R9).
pub const LID_CHAT: &str = "100000000000022@lid";
/// [`MEMBER`]'s LID.
pub const MEMBER_LID: &str = "100000000000044@lid";
/// A group participant whose phone number nobody knows.
pub const UNKNOWN_LID: &str = "100000000000099@lid";

/// Seconds between two seed messages. The last one is sent this long before
/// the clock starts.
const GAP_S: i64 = 180;

/// Who sent a seed message.
#[derive(Clone, Copy)]
enum Sender {
    Me,
    /// The other person in a direct chat.
    Them,
    /// A group member.
    Member(&'static str),
}

/// A seed attachment.
#[derive(Clone, Copy)]
struct Media {
    mimetype: &'static str,
    extension: &'static str,
    filename: Option<&'static str>,
    /// The server couldn't download it: no URL and an `error` (M3-02, R2).
    failed: bool,
}

const IMAGE: Media = Media {
    mimetype: "image/jpeg",
    extension: "jpg",
    filename: None,
    failed: false,
};
const VOICE: Media = Media {
    mimetype: "audio/ogg; codecs=opus",
    extension: "ogg",
    filename: None,
    failed: false,
};
const PDF: Media = Media {
    mimetype: "application/pdf",
    extension: "pdf",
    filename: Some("agenda.pdf"),
    failed: false,
};
const FAILED_VIDEO: Media = Media {
    mimetype: "video/mp4",
    extension: "mp4",
    filename: Some("tour.mp4"),
    failed: true,
};

/// The conversation, oldest first: chat, sender, text or caption, attachment.
const SCRIPT: &[(&str, Sender, &str, Option<Media>)] = &[
    (
        ENGLISH_CHAT,
        Sender::Them,
        "Hi! Are we still on for tomorrow?",
        None,
    ),
    (ENGLISH_CHAT, Sender::Me, "Yes, 10am at the office.", None),
    (
        ENGLISH_CHAT,
        Sender::Them,
        "Great. Can you send the floor plan?",
        None,
    ),
    (ENGLISH_CHAT, Sender::Me, "Here it is", Some(IMAGE)),
    (ENGLISH_CHAT, Sender::Them, "Perfect, thanks 🙏", None),
    (
        ENGLISH_CHAT,
        Sender::Them,
        "Do we need to bring anything?",
        None,
    ),
    // The same person under their LID: older than the newest @c.us message.
    (
        LID_CHAT,
        Sender::Them,
        "Is there parking near the office?",
        None,
    ),
    (ARABIC_CHAT, Sender::Them, "السلام عليكم", None),
    (ARABIC_CHAT, Sender::Me, "وعليكم السلام، كيف حالك؟", None),
    (ARABIC_CHAT, Sender::Them, "الحمد لله بخير، وأنت؟", None),
    (ARABIC_CHAT, Sender::Me, "بخير، شكراً. هل وصلك الملف؟", None),
    (ARABIC_CHAT, Sender::Them, "نعم وصل، شكراً جزيلاً", None),
    (
        GROUP_CHAT,
        Sender::Member(ENGLISH_CHAT),
        "Welcome to the team chat!",
        None,
    ),
    (GROUP_CHAT, Sender::Member(MEMBER), "Thanks! 🎉", None),
    (
        GROUP_CHAT,
        Sender::Me,
        "The agenda for Monday is attached.",
        None,
    ),
    (GROUP_CHAT, Sender::Member(MEMBER), "Agenda", Some(PDF)),
    (ENGLISH_CHAT, Sender::Me, "Just your laptop.", None),
    (ENGLISH_CHAT, Sender::Them, "Ok. Layla says مرحبا 👋", None),
    (ENGLISH_CHAT, Sender::Me, "Ha, tell her hi back!", None),
    (ENGLISH_CHAT, Sender::Them, "Will do.", None),
    (ENGLISH_CHAT, Sender::Me, "See you tomorrow.", None),
    (ENGLISH_CHAT, Sender::Them, "See you!", None),
    (
        GROUP_CHAT,
        Sender::Member(ENGLISH_CHAT),
        "Looks good.",
        None,
    ),
    (GROUP_CHAT, Sender::Me, "I'll book the room.", None),
    (
        GROUP_CHAT,
        Sender::Member(MEMBER),
        "Tour of the new office",
        Some(FAILED_VIDEO),
    ),
    (ARABIC_CHAT, Sender::Them, "سأرسل لك ملاحظاتي اليوم", None),
    (ARABIC_CHAT, Sender::Me, "ممتاز 👍", None),
    (ARABIC_CHAT, Sender::Them, "سأرسل لك رسالة صوتية الآن", None),
    (ARABIC_CHAT, Sender::Me, "تمام، بانتظارها", None),
    (GROUP_CHAT, Sender::Member(MEMBER), "شكراً!", None),
    (
        GROUP_CHAT,
        Sender::Member(ENGLISH_CHAT),
        "Lunch after?",
        None,
    ),
    // Newer than every @c.us message of this person.
    (LID_CHAT, Sender::Them, "Running 5 minutes late.", None),
    (ARABIC_CHAT, Sender::Them, "", Some(VOICE)),
];

/// The two seed sessions, with ids drawn from `clock`.
pub(crate) fn sessions(clock: &mut Clock) -> Vec<Session> {
    let mut chats = vec![
        Chat::new(ENGLISH_CHAT, Some("Alex Rivera")),
        Chat::new(ARABIC_CHAT, Some("ليلى حسن")),
        Chat::new(GROUP_CHAT, Some("Switchloft Team")),
        // An @lid chat has no address-book name.
        Chat::new(LID_CHAT, None),
    ];
    let last_s = CLOCK_START_MS / 1000 - GAP_S;
    let count = i64::try_from(SCRIPT.len()).unwrap_or(i64::MAX);
    for ((chat_id, sender, body, media), position) in SCRIPT.iter().zip(0_i64..) {
        let timestamp = last_s - (count - 1 - position) * GAP_S;
        let message = message(clock, chat_id, *sender, body, *media, timestamp);
        if let Some(chat) = chats.iter_mut().find(|chat| chat.id == *chat_id) {
            chat.insert(message);
        }
    }

    let session = |name, status, config| Session::new(name, status, config, CLOCK_START_MS);
    vec![
        Session {
            me: Some(account()),
            activity_ms: Some(CLOCK_START_MS),
            chats,
            contacts: contacts(),
            lid_pairs: [(ME_LID, ME), (LID_CHAT, ENGLISH_CHAT), (MEMBER_LID, MEMBER)]
                .map(|(lid, pn)| (lid.to_owned(), pn.to_owned()))
                .to_vec(),
            groups: vec![group().to_json()],
            pictures: [ENGLISH_CHAT, LID_CHAT, GROUP_CHAT]
                .map(str::to_owned)
                .to_vec(),
            ..session(
                SESSION,
                SessionStatus::Working,
                json!({ "metadata": { "switchloft.seed": "builtin" }, "debug": false }),
            )
        },
        session(
            STOPPED_SESSION,
            SessionStatus::Stopped,
            json!({ "metadata": { "team": "sales" }, "debug": false }),
        ),
    ]
}

/// `MeInfo` of [`ME`]: the account of [`SESSION`], and of every session that
/// pairs in a scenario.
pub(crate) fn account() -> Value {
    json!({
        "id": ME,
        "lid": ME_LID,
        "jid": "11111111111:1@s.whatsapp.net",
        "pushName": "Switchloft Mock",
        "reachoutTimelock": null,
        "messageCapping": null,
    })
}

/// A contact in the research's shape (contacts §4.1).
fn contact(id: &str, name: Option<&str>, pushname: Option<&str>, kind: ContactKind) -> Value {
    let number = id.strip_suffix("@c.us").map(str::to_owned);
    json!({
        "id": id,
        "number": number,
        "name": name,
        "pushname": pushname,
        "shortName": name.and_then(|name| name.split(' ').next()),
        "isMe": kind == ContactKind::Me,
        "isGroup": kind == ContactKind::Group,
        "isWAContact": kind != ContactKind::Group,
        "isMyContact": kind == ContactKind::Saved,
        "isBlocked": false,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContactKind {
    Me,
    /// In the phone's address book.
    Saved,
    /// On WhatsApp, not in the address book.
    Unsaved,
    Group,
}

/// `GET /api/contacts/all`'s seed: me, the two direct chats' contacts, the
/// group member (known only by LID) and the group.
fn contacts() -> Vec<Value> {
    vec![
        contact(ME, None, Some("Switchloft Mock"), ContactKind::Me),
        contact(
            ENGLISH_CHAT,
            Some("Alex Rivera"),
            Some("Alex"),
            ContactKind::Saved,
        ),
        contact(
            ARABIC_CHAT,
            Some("ليلى حسن"),
            Some("ليلى"),
            ContactKind::Saved,
        ),
        contact(MEMBER_LID, None, Some("Sam"), ContactKind::Unsaved),
        contact(
            GROUP_CHAT,
            Some("Switchloft Team"),
            None,
            ContactKind::Group,
        ),
    ]
}

/// [`GROUP_CHAT`]'s info: every participant by LID, `pn` where known.
fn group() -> GroupInfo {
    let member = |id: &str, pn: Option<&str>, role| Participant {
        id: id.to_owned(),
        pn: pn.map(str::to_owned),
        role,
    };
    GroupInfo {
        id: GROUP_CHAT.to_owned(),
        subject: "Switchloft Team".to_owned(),
        description: "Planning and updates for the team.".to_owned(),
        invite: Some("https://chat.whatsapp.com/MOCKINVITE0001".to_owned()),
        members_can_add_new_member: false,
        members_can_send_messages: true,
        new_members_approval_required: false,
        participants: vec![
            member(ME_LID, Some(ME), Role::Superadmin),
            member(LID_CHAT, Some(ENGLISH_CHAT), Role::Admin),
            member(MEMBER_LID, Some(MEMBER), Role::Participant),
            member(UNKNOWN_LID, None, Role::Participant),
        ],
    }
}

/// A `WAMessage` (research §4.2). A media URL is stored as a path; the routes
/// put the mock's base URL in front of it (R8).
fn message(
    clock: &mut Clock,
    chat: &str,
    sender: Sender,
    body: &str,
    media: Option<Media>,
    timestamp: i64,
) -> Value {
    let wa_id = format!("3EB0{:016X}", clock.next_counter());
    let (id, from, to, participant, from_me) = match sender {
        Sender::Me => (format!("true_{chat}_{wa_id}"), ME, chat, None, true),
        Sender::Them => (format!("false_{chat}_{wa_id}"), chat, ME, None, false),
        Sender::Member(member) => (
            format!("false_{chat}_{wa_id}_{member}"),
            chat,
            ME,
            Some(member),
            false,
        ),
    };
    let media = media.map(|media| {
        let (url, error) = if media.failed {
            (
                Value::Null,
                json!({ "message": "Failed to download media" }),
            )
        } else {
            let path = format!("/api/files/{SESSION}/{wa_id}.{}", media.extension);
            (json!(path), Value::Null)
        };
        json!({
            "url": url,
            "mimetype": media.mimetype,
            "filename": media.filename,
            "error": error,
        })
    });
    let (ack, ack_name) = if from_me { (3, "READ") } else { (2, "DEVICE") };
    json!({
        "id": id,
        "timestamp": timestamp,
        "from": from,
        "fromMe": from_me,
        "to": to,
        "participant": participant,
        "body": body,
        "hasMedia": media.is_some(),
        "media": media,
        "ack": ack,
        "ackName": ack_name,
        "replyTo": null,
        "_data": {},
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::message_timestamp;

    #[test]
    fn every_seed_message_is_before_the_clock_starts() {
        let sessions = sessions(&mut Clock::new(0));
        let newest = sessions[0]
            .chats
            .iter()
            .filter_map(Chat::last_timestamp)
            .max()
            .expect("messages");
        assert!(newest < CLOCK_START_MS / 1000);
    }

    #[test]
    fn every_script_line_lands_in_a_chat() {
        let sessions = sessions(&mut Clock::new(0));
        let stored: usize = sessions[0]
            .chats
            .iter()
            .map(|chat| chat.messages.len())
            .sum();
        assert_eq!(stored, SCRIPT.len());
    }

    fn chat<'a>(session: &'a Session, id: &str) -> Option<&'a Chat> {
        session.chats.iter().find(|chat| chat.id == id)
    }

    #[test]
    fn seed_pair_person_has_both_chats_and_group_participants_are_lids() {
        let sessions = sessions(&mut Clock::new(0));
        let default = &sessions[0];
        let english = chat(default, ENGLISH_CHAT).expect("the @c.us chat");
        let lid = chat(default, LID_CHAT).expect("the @lid chat");
        assert_eq!(lid.messages.len(), 2);
        assert!(
            default
                .lid_pairs
                .contains(&(LID_CHAT.to_owned(), ENGLISH_CHAT.to_owned())),
            "the pair is known"
        );
        // One @lid message is older than the newest @c.us one, one is newer,
        // and none share a timestamp with it (merge order is then unambiguous).
        let newest_cus = english.last_timestamp().expect("messages");
        let lid_times: Vec<i64> = lid.messages.iter().map(message_timestamp).collect();
        assert!(lid_times.iter().any(|t| *t < newest_cus));
        assert!(lid_times.iter().any(|t| *t > newest_cus));
        let all_times: Vec<i64> = english.messages.iter().map(message_timestamp).collect();
        assert!(lid_times.iter().all(|t| !all_times.contains(t)));

        let group = default
            .groups
            .iter()
            .find(|group| group["id"] == GROUP_CHAT)
            .expect("the group's info");
        let participants = group["participants"].as_array().expect("participants");
        assert_eq!(participants.len(), 4);
        for participant in participants {
            let id = participant["id"].as_str().expect("an id");
            assert!(id.ends_with("@lid"), "{id}");
        }
        assert!(
            participants
                .iter()
                .any(|p| p["id"] == UNKNOWN_LID && p.get("pn").is_none()),
            "one participant has no known phone number"
        );
    }

    #[test]
    fn seed_has_contacts_lid_pairs_pictures_and_a_failed_download() {
        let sessions = sessions(&mut Clock::new(0));
        let default = &sessions[0];
        let contact_ids: Vec<&str> = default
            .contacts
            .iter()
            .filter_map(|contact| contact["id"].as_str())
            .collect();
        for id in [ME, ENGLISH_CHAT, ARABIC_CHAT, MEMBER_LID, GROUP_CHAT] {
            assert!(contact_ids.contains(&id), "{id} is a contact");
        }
        assert_eq!(default.lid_pairs.len(), 3);
        assert!(default.pictures.contains(&ENGLISH_CHAT.to_owned()));
        assert!(default.pictures.contains(&GROUP_CHAT.to_owned()));
        assert!(!default.pictures.contains(&ARABIC_CHAT.to_owned()));
        let failed = default
            .chats
            .iter()
            .flat_map(|chat| &chat.messages)
            .filter(|message| !message["media"]["error"].is_null() && message["media"].is_object())
            .count();
        assert_eq!(failed, 1, "one media download failed");
        assert!(
            sessions[1].contacts.is_empty(),
            "the STOPPED session has none"
        );
    }

    #[test]
    fn the_seed_has_33_messages() {
        let sessions = sessions(&mut Clock::new(0));
        let stored: usize = sessions[0]
            .chats
            .iter()
            .map(|chat| chat.messages.len())
            .sum();
        assert_eq!(stored, 33);
    }

    #[test]
    fn seed_ids_keep_the_docs_style() {
        // Runs of one digit (11111111111@c.us), never real-looking numbers.
        for id in [ME, ENGLISH_CHAT, ARABIC_CHAT, MEMBER] {
            let digits = id.trim_end_matches("@c.us");
            assert_eq!(digits.len(), 11, "{id}");
            assert!(
                digits.chars().all(|c| c == digits.as_bytes()[0] as char),
                "{id}"
            );
        }
        for id in [ME_LID, LID_CHAT, MEMBER_LID, UNKNOWN_LID] {
            assert!(
                id.starts_with("1000000000000") && id.ends_with("@lid"),
                "{id}"
            );
        }
    }

    #[test]
    fn message_ids_come_from_the_seeded_counter() {
        let first = sessions(&mut Clock::new(0));
        let again = sessions(&mut Clock::new(0));
        let other = sessions(&mut Clock::new(100));
        let id = |s: &[Session]| s[0].chats[0].messages[0]["id"].clone();
        assert_eq!(id(&first), id(&again));
        assert_ne!(id(&first), id(&other));
    }
}
