//! The core's diagnostics report from a real store and the mock (spec M5-05,
//! AC1): nothing personal in it, and with names on, only the names more.

use waha_mock::Fault;
use waha_mock::seed::{ENGLISH_CHAT, ME, ME_LID};

use super::*;
use crate::diagnostics::{ReportEnv, render};
use crate::inbox::Direction;

/// A `traceparent` as WAHA sends it, and the trace id in it.
const TRACEPARENT: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const TRACE_ID: &str = "0af7651916cd43dd8448eb211c80319c";

/// What the bridge and the UI would say.
fn facts() -> ReportEnv {
    ReportEnv {
        app_version: "0.0.0".to_owned(),
        git_commit: "abc1234".to_owned(),
        frb_version: "2.13.0".to_owned(),
        flutter_version: "3.50.1".to_owned(),
        dart_version: "3.14.0".to_owned(),
        os: "macos".to_owned(),
        os_version: "Version 15.2".to_owned(),
        cpu_arch: "arm64".to_owned(),
        ui_language: "en".to_owned(),
        ui_direction: "ltr".to_owned(),
    }
}

/// The part of a WhatsApp id before the `@`: the phone number, for a
/// `@c.us` one.
fn user(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// AC1 (R5): a store with a server whose name holds its URL, another host
/// and a phone number, sessions with their accounts, a chat's messages, a
/// setting with all of it, and errors of calls with the chat's and a
/// message's ids in their paths. The report has none of it, with names off
/// or on; with names on, it only has the names more.
#[tokio::test]
async fn the_report_has_nothing_personal_and_names_only_when_asked() {
    let dir = TempDir::new();
    let (app, events, mock, server) = connected_to(&dir, waha_mock::Engine::Gows, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    let _events = after_first_sync(&app, events, &key).await;
    let name = format!(
        "Office {} waha.example.com +49 170 1234567",
        mock.base_url()
    );
    let patch = ServerPatch::new(Some(name), None, None);
    app.servers().update(server, patch).await.expect("renames");

    // What the first sync stored: ids, text, captions and file names.
    let english = ChatRef {
        session: key.clone(),
        chat_id: ENGLISH_CHAT.parse().expect("a chat id"),
    };
    let page = app
        .messages(english.clone(), None, Direction::Older, 100)
        .await
        .expect("a page");
    assert!(!page.items.is_empty(), "the chat has messages");
    let mut secrets: Vec<String> = vec![
        DEFAULT_API_KEY.to_owned(),
        mock.base_url().to_owned(),
        mock.addr().ip().to_string(),
        format!(":{}", mock.addr().port()),
        "waha.example.com".to_owned(),
        "1234567".to_owned(),
        ME.to_owned(),
        user(ME).to_owned(),
        ME_LID.to_owned(),
        user(ME_LID).to_owned(),
        ENGLISH_CHAT.to_owned(),
        user(ENGLISH_CHAT).to_owned(),
        "@c.us".to_owned(),
        "@lid".to_owned(),
    ];
    for message in &page.items {
        secrets.push(message.id.to_string());
        secrets.push(message.id.canonical_string());
        let filename = message
            .media
            .as_ref()
            .and_then(|media| media.filename.clone());
        // A word of a few letters could be in any report.
        let texts = message.body.iter().chain(&filename);
        secrets.extend(texts.filter(|text| text.len() > 8).cloned());
    }

    // Errors of calls with the session, the chat and a message in their
    // paths.
    mock.fault(
        "/api/{session}/chats/{chat_id}/messages/read",
        Fault::status(500).traceparent(TRACEPARENT),
    )
    .expect("fault");
    let _ = app.mark_read(english.clone()).await;
    let client = app.servers().client(server).await.expect("a client");
    mock.fault(
        "/api/{session}/chats/{chat_id}/messages/{message_id}",
        Fault::status(404),
    )
    .expect("fault");
    let first = &page.items[0].id;
    let _ = client
        .message(SESSION, &english.chat_id, first, false)
        .await;
    let errors = app.servers().errors().entries();
    assert!(errors.len() >= 2, "{errors:?}");

    // A setting with all of it.
    let setting = json!({
        "key": DEFAULT_API_KEY, "url": mock.base_url(), "me": ME, "chat": ENGLISH_CHAT
    });
    app.set_setting("diagnostics.test".to_owned(), setting)
        .await
        .expect("stores");

    let input = app.diagnostics(facts()).await.expect("reads");
    let without = render(&input, false);
    let with = render(&input, true);
    for report in [&without, &with] {
        for secret in &secrets {
            assert!(!report.contains(secret.as_str()), "{secret:?} in\n{report}");
        }
        assert!(report.contains(TRACE_ID), "the trace id helps: {report}");
        assert!(report.contains("server-1"), "{report}");
        assert!(report.contains("session-1"), "{report}");
        assert!(
            report.contains("/api/{session}/chats/{chatId}/messages/read"),
            "{report}"
        );
    }

    // With names on, the only addition is the names, as they are shown.
    let sessions = app.sessions(None).await.expect("lists");
    assert!(sessions.len() >= 2, "both of the mock's sessions");
    let shown_server = "(name hidden)";
    let mut stripped = with.replace(&format!(" \"{shown_server}\""), "");
    for session in &sessions {
        stripped = stripped.replace(&format!(" \"{}\"", session.key.name), "");
    }
    assert_eq!(stripped, without);
    assert!(
        with.contains(&format!("server-1 \"{shown_server}\"")),
        "{with}"
    );
    for session in &sessions {
        let line = format!(" \"{}\" on server-1", session.key.name);
        assert!(with.contains(&line), "{line}\n{with}");
    }
}

/// LOW-5, MEDIUM-B (R5): a name that holds the server's real API key, also
/// with an invisible mark inside it, never shows the key, with names on:
/// the core takes the marks out and masks the keys it holds before the
/// report is written, and never hands them out. A name with a masked key
/// is hidden whole.
#[tokio::test]
async fn a_name_with_the_servers_key_shows_without_it() {
    let dir = TempDir::new();
    let (app, _events, _mock, server) = connected_to(&dir, waha_mock::Engine::Gows, |_| {}).await;
    let (head, tail) = DEFAULT_API_KEY.split_at(3);
    for name in [
        format!("prod {DEFAULT_API_KEY} box"),
        format!("prod {head}\u{200b}{tail} box"),
        format!("prod {} box", DEFAULT_API_KEY.to_uppercase()),
    ] {
        let patch = ServerPatch::new(Some(name.clone()), None, None);
        app.servers().update(server, patch).await.expect("renames");
        let input = app.diagnostics(facts()).await.expect("reads");
        let with = render(&input, true).to_lowercase();
        assert!(!with.contains(DEFAULT_API_KEY), "{name:?}\n{with}");
        assert!(
            with.lines()
                .any(|line| line == "server-1 \"(name hidden)\""),
            "{name:?}\n{with}"
        );
    }
}
