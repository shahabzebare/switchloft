//! Sets `SWITCHLOFT_BUILD_COMMIT`, the git commit the app is built from, for
//! the diagnostics report (spec M5-05, R1):
//! - `SWITCHLOFT_GIT_COMMIT` from the environment when it is set and not
//!   blank, as a source tarball or Flatpak build can pass it;
//! - else a 12-digit short hash of `HEAD`;
//! - else, without git, `unknown`.
//!
//! Nothing is downloaded or written. It runs again when that variable or
//! `HEAD` changes.

use std::path::Path;
use std::process::Command;

/// The variable a build without git can set.
const OVERRIDE: &str = "SWITCHLOFT_GIT_COMMIT";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={OVERRIDE}");
    let given = std::env::var(OVERRIDE)
        .ok()
        .map(|commit| commit.trim().to_owned())
        .filter(|commit| !commit.is_empty());
    let commit = given
        .or_else(|| git(&["rev-parse", "--short=12", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=SWITCHLOFT_BUILD_COMMIT={commit}");
    // Built again when HEAD moves: HEAD itself names the branch, the branch's
    // ref its commit, and packed refs may hold it instead. Every commit,
    // checkout and reset also adds a line to HEAD's log. In a worktree git
    // answers with the worktree's HEAD and the shared refs.
    let mut watched = vec![
        git(&["rev-parse", "--git-path", "HEAD"]),
        git(&["rev-parse", "--git-path", "logs/HEAD"]),
    ];
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        watched.push(git(&["rev-parse", "--git-path", &branch]));
    }
    watched.push(git(&["rev-parse", "--git-path", "packed-refs"]));
    // A path that doesn't exist would run this script on every build.
    for path in watched.into_iter().flatten() {
        if Path::new(&path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

/// What `git args` prints in this crate's folder, trimmed, when it runs and
/// succeeds with some output.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
