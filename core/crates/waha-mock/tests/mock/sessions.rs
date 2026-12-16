//! `GET /api/sessions`, `GET /api/sessions/{name}` and the built-in sessions
//! (R2, R7, AC1; spec M1-14, R3).

use serde_json::Value;
use waha_mock::MockError;
use waha_mock::seed::{ME, SESSION, STOPPED_SESSION};

use crate::common::{get, keys, start};

fn names(sessions: &Value) -> Vec<&str> {
    sessions
        .as_array()
        .expect("a list")
        .iter()
        .map(|session| session["name"].as_str().expect("a name"))
        .collect()
}

#[tokio::test]
async fn the_list_leaves_out_stopped_sessions() {
    let mock = start().await;
    let (status, sessions) = get(&mock, "/api/sessions").await;
    assert_eq!(status, 200);
    assert_eq!(names(&sessions), [SESSION]);
}

#[tokio::test]
async fn all_true_includes_stopped_sessions() {
    let mock = start().await;
    let (_, sessions) = get(&mock, "/api/sessions?all=true").await;
    assert_eq!(names(&sessions), [SESSION, STOPPED_SESSION]);
    assert_eq!(sessions[0]["status"], "WORKING");
    assert_eq!(sessions[1]["status"], "STOPPED");
}

#[tokio::test]
async fn sessions_have_the_session_info_shape() {
    let mock = start().await;
    let (_, sessions) = get(&mock, "/api/sessions?all=true").await;
    for session in sessions.as_array().expect("a list") {
        assert_eq!(
            keys(session),
            [
                "assignedWorker",
                "config",
                "me",
                "name",
                "presence",
                "status",
                "timestamps"
            ]
        );
        assert!(session["timestamps"].get("activity").is_some());
    }
    let working = &sessions[0];
    assert_eq!(working["me"]["id"], ME);
    assert!(working["me"]["pushName"].is_string());
    assert!(working["config"]["metadata"].is_object());
    assert_eq!(
        sessions[1]["me"],
        Value::Null,
        "a STOPPED session has no me"
    );
}

/// Spec M1-14, R3: one session by name is the same object as in the list,
/// also when it is stopped.
#[tokio::test]
async fn one_session_comes_by_name_as_in_the_list() {
    let mock = start().await;
    let (_, sessions) = get(&mock, "/api/sessions?all=true").await;
    for (index, name) in [SESSION, STOPPED_SESSION].into_iter().enumerate() {
        let (status, session) = get(&mock, &format!("/api/sessions/{name}")).await;
        assert_eq!(status, 200, "{name}");
        assert_eq!(session, sessions[index], "{name}");
    }
}

#[tokio::test]
async fn an_unknown_session_name_gets_404() {
    let mock = start().await;
    let (status, body) = get(&mock, "/api/sessions/nobody").await;
    assert_eq!(status, 404);
    assert_eq!(body["message"], "Session \"nobody\" does not exist");
}

/// Spec M1-15, AC2: a session someone deleted is in no answer any more.
#[tokio::test]
async fn a_removed_session_is_gone_from_the_list_and_by_name() {
    let mock = start().await;
    mock.remove_session(STOPPED_SESSION).expect("removes");
    let (_, sessions) = get(&mock, "/api/sessions?all=true").await;
    assert_eq!(names(&sessions), [SESSION]);
    let (status, _) = get(&mock, &format!("/api/sessions/{STOPPED_SESSION}")).await;
    assert_eq!(status, 404);
    assert_eq!(
        mock.remove_session(STOPPED_SESSION),
        Err(MockError::UnknownSession(STOPPED_SESSION.to_owned()))
    );
}
