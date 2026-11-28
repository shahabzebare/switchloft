//! `GET /api/sessions` and the built-in sessions (R2, R7, AC1).

use serde_json::Value;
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
