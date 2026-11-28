//! Request logs never contain an API key (R9).

use std::sync::{Arc, Mutex};

use waha_mock::MockConfig;

use crate::common::{get_with_key, start_with, ws, ws_connect};

const SECRET: &str = "s3cr3t-key-0042";

#[tokio::test]
async fn logs_never_contain_the_key() {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&lines);
    let mock = start_with(MockConfig {
        api_key: SECRET.to_owned(),
        log: Some(Arc::new(move |line: &str| {
            sink.lock().expect("lock").push(line.to_owned());
        })),
        ..MockConfig::default()
    })
    .await;

    get_with_key(&mock, "/api/sessions", Some(SECRET)).await;
    get_with_key(
        &mock,
        &format!("/api/sessions?all=true&x-api-key={SECRET}"),
        None,
    )
    .await;
    get_with_key(&mock, "/api/sessions?x-api-key=s3cr3t-wrong-guess", None).await;
    let _socket = ws(&mock, &format!("x-api-key={SECRET}&session=*&events=*")).await;
    let _ = ws_connect(&mock, "x-api-key=s3cr3t-wrong-guess&session=*").await;
    // The key under a name WAHA doesn't read, and a value with a line break.
    get_with_key(&mock, &format!("/api/sessions?apiKey={SECRET}"), None).await;
    get_with_key(&mock, "/api/sessions?note=one%0Atwo", Some(SECRET)).await;

    let lines = lines.lock().expect("lock").clone();
    assert!(lines.len() >= 7, "one line per request: {lines:#?}");
    for line in &lines {
        assert!(!line.contains("s3cr3t"), "a key leaked: {line}");
        assert!(!line.contains('\n'), "one line per request: {line:?}");
    }
    assert!(
        lines.iter().any(|line| line.contains("all=true")),
        "other query params are kept: {lines:#?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("x-api-key=***")),
        "the key is masked, not dropped: {lines:#?}"
    );
}
