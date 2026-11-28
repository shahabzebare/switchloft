//! The `waha-mock` binary: flags, defaults and the built-in seed (R7).

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use reqwest::StatusCode;
use serde_json::Value;

/// Kills the child process when the test ends, even if it fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the binary and returns it with the base URL it prints.
fn spawn(args: &[&str]) -> (Running, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_waha-mock"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the binary starts");
    let stdout = child.stdout.take().expect("piped stdout");
    let running = Running(child);
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .expect("the binary prints a line");
    let base = line
        .split_whitespace()
        .find(|word| word.starts_with("http://"))
        .unwrap_or_else(|| panic!("no URL in {line:?}"))
        .to_owned();
    (running, base)
}

async fn get(base: &str, path: &str, key: &str) -> (StatusCode, Value) {
    let response = reqwest::Client::new()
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
    let (_running, base) = spawn(&[
        "--port",
        "0",
        "--api-key",
        "cli-key",
        "--engine",
        "noweb",
        "--version",
        "2026.3.1",
    ]);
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
