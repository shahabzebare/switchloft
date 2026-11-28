//! The `gen-fixtures` binary (P0-08, R4): output folder, seed and errors.

use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Numbers every temp folder, so parallel tests (threads of one process, so
/// one pid) never share or delete each other's folders (#167).
static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// Runs the binary in its own temporary folder, so a parsing bug that falls
/// back to a relative path can never write into the source tree.
fn run(args: &[&str]) -> Output {
    let cwd = temp_dir("cwd");
    std::fs::create_dir_all(&cwd).expect("a temp folder");
    let output = Command::new(env!("CARGO_BIN_EXE_gen-fixtures"))
        .args(args)
        .current_dir(&cwd)
        .output()
        .expect("gen-fixtures runs");
    let _ = std::fs::remove_dir_all(&cwd);
    output
}

/// A fresh path in the system temp folder, unique to this process and call.
/// Deletes anything already there (a leftover from an earlier process that
/// had the same pid).
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "waha-mock-gen-{name}-{}-{}",
        std::process::id(),
        FOLDERS.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn it_writes_the_chat_into_out_tenk() {
    let out = temp_dir("out");
    let result = run(&["--out", out.to_str().expect("a UTF-8 path"), "--seed", "1"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for file in ["messages.jsonl", "chat.json", "manifest.json"] {
        assert!(out.join("tenk").join(file).is_file(), "{file}");
    }
    assert!(out.join("tenk/media").is_dir());
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("tenk/manifest.json")).expect("manifest.json"),
    )
    .expect("JSON");
    assert_eq!(manifest["seed"], "0x0000000000000001");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn flags_take_inline_values_and_hex_seeds() {
    let out = temp_dir("inline");
    let out_flag = format!("--out={}", out.to_str().expect("a UTF-8 path"));
    let result = run(&[&out_flag, "--seed=0x10"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest = std::fs::read_to_string(out.join("tenk/manifest.json")).expect("manifest");
    assert!(manifest.contains("0x0000000000000010"), "{manifest}");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn bad_input_exits_2_and_names_the_problem() {
    for (args, expected) in [
        (&["--seed", "banana"][..], "banana"),
        (&["--bogus"][..], "--bogus"),
        (&["--out"][..], "--out needs a value"),
        // An empty value would write ./tenk wherever the command runs.
        (&["--out="][..], "--out needs a value"),
        // A missing value must not swallow the next flag as a folder name.
        (&["--out", "--seed", "5"][..], "--out needs a value"),
    ] {
        let result = run(args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert!(stderr.contains("Usage"), "{args:?}: usage is printed");
    }
}

#[test]
fn parallel_runs_all_start_and_exit_2() {
    // Tests run as threads of one process. Each `run` must get its own folder,
    // or one thread deletes it while another starts the binary there (#167).
    // The barrier starts all threads at once, to make any overlap likely.
    const THREADS: usize = 8;
    let start = std::sync::Barrier::new(THREADS);
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                for _ in 0..4 {
                    assert_eq!(run(&["--bogus"]).status.code(), Some(2));
                }
            });
        }
    });
}
