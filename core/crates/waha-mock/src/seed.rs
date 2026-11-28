//! The built-in seed (R7): sessions `default` (WORKING) and `sales` (STOPPED),
//! and three chats in `default`: English, Arabic and a group, 30 messages in all.
//!
//! Ids follow the docs' style (`11111111111@c.us`), never real-looking numbers.
//! Message ids come from the seeded counter, so they are the same on every run.

use serde_json::{Value, json};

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
/// A group member besides [`ENGLISH_CHAT`]'s contact.
const MEMBER: &str = "44444444444@c.us";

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

/// A seed attachment: mimetype, file extension and file name.
type Media = (&'static str, &'static str, Option<&'static str>);

const IMAGE: Media = ("image/jpeg", "jpg", None);
const VOICE: Media = ("audio/ogg; codecs=opus", "ogg", None);
const PDF: Media = ("application/pdf", "pdf", Some("agenda.pdf"));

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
    (ARABIC_CHAT, Sender::Them, "", Some(VOICE)),
];

/// The two seed sessions, with ids drawn from `clock`.
pub(crate) fn sessions(clock: &mut Clock) -> Vec<Session> {
    let mut chats = vec![
        Chat::new(ENGLISH_CHAT, Some("Alex Rivera")),
        Chat::new(ARABIC_CHAT, Some("ليلى حسن")),
        Chat::new(GROUP_CHAT, Some("Switchloft Team")),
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

    vec![
        Session {
            name: SESSION.to_owned(),
            status: "WORKING",
            me: Some(json!({
                "id": ME,
                "lid": "100000000000001@lid",
                "jid": "11111111111:1@s.whatsapp.net",
                "pushName": "Switchloft Mock",
                "reachoutTimelock": null,
                "messageCapping": null,
            })),
            config: json!({ "metadata": { "switchloft.seed": "builtin" }, "debug": false }),
            activity_ms: Some(CLOCK_START_MS),
            chats,
        },
        Session {
            name: STOPPED_SESSION.to_owned(),
            status: "STOPPED",
            me: None,
            config: json!({ "metadata": { "team": "sales" }, "debug": false }),
            activity_ms: None,
            chats: Vec::new(),
        },
    ]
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
    let media = media.map(|(mimetype, extension, filename)| {
        json!({
            "url": format!("/api/files/{SESSION}/{wa_id}.{extension}"),
            "mimetype": mimetype,
            "filename": filename,
            "error": null,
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
