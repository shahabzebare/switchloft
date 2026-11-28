//! The `waha-mock` binary: flags, defaults and the built-in seed (R7).

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use reqwest::StatusCode;
use serde_json::Value;

use crate::common::{WAIT, client};

/// Kills the child process when the test ends, even if it fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the binary and returns it with the base URL from its first stdout
/// line. Waits at most [`WAIT`]; on failure the panic shows the binary's stderr.
/// Blocking: call it through `spawn_blocking` from async tests.
fn spawn(args: &[String]) -> (Running, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_waha-mock"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let running = Running(child);

    // Keep draining stderr (request logs), so the child never blocks on a full pipe.
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    // Read the startup line on its own thread, and keep the pipe open
    // afterwards: the binary prints only that line to stdout.
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let _ = tx.send(lines.next());
        for _ in lines {}
    });
    let line = match rx.recv_timeout(WAIT) {
        Ok(Some(Ok(line))) => line,
        other => {
            // Stop the child first, so its stderr is complete.
            drop(running);
            let stderr = errors.join().unwrap_or_default();
            panic!("no startup line ({other:?}); stderr:\n{stderr}");
        }
    };
    let base = line
        .split_whitespace()
        .find(|word| word.starts_with("http://"))
        .unwrap_or_else(|| panic!("no URL in {line:?}"))
        .to_owned();
    (running, base)
}

async fn get(base: &str, path: &str, key: &str) -> (StatusCode, Value) {
    let response = client()
        .get(format!("{base}{path}"))
        .header("X-Api-Key", key)
        .send()
        .await
        .expect("the request completes");
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn the_binary_serves_the_seed_with_its_flags() {
    let args = [
        "--port",
        "0",
        "--api-key",
        "cli-key",
        "--engine",
        "noweb",
        "--version",
        "2026.3.1",
    ]
    .map(str::to_owned);
    // Re-raise a failed start as is, so the binary's stderr prints readably.
    let (_running, base) = tokio::task::spawn_blocking(move || spawn(&args))
        .await
        .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));
    let (status, ping) = get(&base, "/ping", "").await;
    assert_eq!(
        (status, ping["message"].as_str()),
        (StatusCode::OK, Some("pong"))
    );

    let (_, version) = get(&base, "/api/server/version", "cli-key").await;
    assert_eq!(version["engine"], "NOWEB");
    assert_eq!(version["version"], "2026.3.1");

    let (status, _) = get(&base, "/api/sessions", "dev-key").await;
    assert_eq!(status, 401, "--api-key replaces the default key");
    let (_, sessions) = get(&base, "/api/sessions?all=true", "cli-key").await;
    assert_eq!(sessions.as_array().map(Vec::len), Some(2));
}

#[tokio::test]
async fn seed_tenk_serves_the_10k_chat() {
    let args = ["--port", "0", "--seed", "tenk"].map(str::to_owned);
    // Re-raise a failed start as is, so the binary's stderr prints readably.
    let (_running, base) = tokio::task::spawn_blocking(move || spawn(&args))
        .await
        .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));
    let chat = waha_mock::fixtures::tenk::CHAT_ID.replace('@', "%40");
    let path = format!("/api/default/chats/{chat}/messages?limit=50");
    let (status, page) = get(&base, &path, "dev-key").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page.as_array().map(Vec::len), Some(50));
}

#[test]
fn a_bad_flag_exits_with_usage() {
    let output = Command::new(env!("CARGO_BIN_EXE_waha-mock"))
        .args(["--engine", "chrome"])
        .output()
        .expect("the binary runs");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("chrome"), "{stderr}");
    assert!(stderr.contains("--port"), "usage is printed: {stderr}");
}
