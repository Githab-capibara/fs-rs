//! Shared fixtures for integration tests against real Git repositories.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Run a Git command inside `dir` and assert it succeeded.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("running git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Create an upstream repository with one commit on `main`.
pub fn make_upstream(root: &Path) -> PathBuf {
    let path = root.join("upstream");
    std::fs::create_dir_all(&path).unwrap();
    git(&path, &["init", "-q", "-b", "main"]);
    git(&path, &["config", "user.email", "upstream@example.com"]);
    git(&path, &["config", "user.name", "Upstream"]);
    std::fs::write(path.join("a.txt"), "one\n").unwrap();
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "First upstream commit"]);
    path
}

/// Clone `upstream` into a fork that starts at the same commit.
pub fn make_fork(root: &Path, upstream: &Path) -> PathBuf {
    let path = root.join("fork");
    git(
        root,
        &[
            "clone",
            "-q",
            upstream.to_str().unwrap(),
            path.to_str().unwrap(),
        ],
    );
    git(&path, &["config", "user.email", "upstream@example.com"]);
    git(&path, &["config", "user.name", "Fork"]);
    path
}

/// Add an upstream commit with a body.
pub fn add_second_upstream_commit(upstream: &Path) {
    std::fs::write(upstream.join("b.txt"), "two\n").unwrap();
    git(upstream, &["add", "."]);
    git(
        upstream,
        &[
            "commit",
            "-q",
            "-m",
            "Second upstream commit\n\nWith a body",
        ],
    );
}
