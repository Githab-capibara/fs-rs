//! Integration tests of the catalogue against real repositories.

use std::path::Path;

use fsrs_core::Repo;
use fsrs_core::catalog::{commit_url, sync_repo, to_upstream_commit};

mod common;
use common::{add_second_upstream_commit as add_upstream_commit, git, make_fork, make_upstream};

/// Build the repository row of a fork.
fn repo_row(id: i64, fork: &Path, upstream: &Path) -> Repo {
    Repo {
        id,
        name: "fork".to_string(),
        path: fork.to_path_buf(),
        upstream_url: upstream.to_str().unwrap().to_string(),
        upstream_web: "https://example.com/upstream".to_string(),
        main_branch: "main".to_string(),
        pending_commits: 0,
        last_fetched_at: None,
    }
}

#[test]
fn the_commit_url_points_at_the_upstream_project() {
    assert_eq!(
        commit_url("https://github.com/owner/project", "abc123"),
        "https://github.com/owner/project/commit/abc123"
    );
    assert_eq!(
        commit_url("https://github.com/owner/project/", "abc123"),
        "https://github.com/owner/project/commit/abc123"
    );
    assert_eq!(commit_url("", "abc123"), "");
}

#[test]
fn a_pending_commit_becomes_an_upstream_commit() {
    let temp = tempfile::tempdir().unwrap();
    let upstream = make_upstream(temp.path());
    let fork = make_fork(temp.path(), &upstream);
    add_upstream_commit(&upstream);

    let repo = fsrs_core::git::GitRepo::open(&fork).unwrap();
    repo.ensure_upstream_remote(upstream.to_str().unwrap())
        .unwrap();
    repo.fetch_upstream("main").unwrap();
    let pending = repo.pending_commits("main").unwrap();

    let commit = to_upstream_commit(42, pending[0].clone(), "https://example.com/upstream");
    assert_eq!(commit.repo_id, 42);
    assert_eq!(commit.summary, "Second upstream commit");
    assert_eq!(commit.body, "With a body");
    assert_eq!(commit.files, vec!["b.txt".to_string()]);
    assert_eq!(
        commit.url,
        format!("https://example.com/upstream/commit/{}", commit.sha)
    );
}

#[test]
fn synchronising_lists_the_commits_that_are_missing() {
    let temp = tempfile::tempdir().unwrap();
    let upstream = make_upstream(temp.path());
    let fork = make_fork(temp.path(), &upstream);
    add_upstream_commit(&upstream);

    let commits = sync_repo(&repo_row(1, &fork, &upstream), &mut Default::default()).unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].summary, "Second upstream commit");
    assert_eq!(commits[0].repo_id, 1);
    assert!(
        commits[0]
            .url
            .starts_with("https://example.com/upstream/commit/")
    );
}

#[test]
fn synchronising_a_fork_that_is_up_to_date_finds_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let upstream = make_upstream(temp.path());
    let fork = make_fork(temp.path(), &upstream);
    add_upstream_commit(&upstream);

    git(
        &fork,
        &["fetch", "-q", "origin", "main:refs/remotes/origin/main"],
    );
    git(&fork, &["reset", "--hard", "origin/main"]);

    let commits = sync_repo(&repo_row(1, &fork, &upstream), &mut Default::default()).unwrap();
    assert!(commits.is_empty());
}

#[test]
fn synchronising_creates_the_upstream_remote() {
    let temp = tempfile::tempdir().unwrap();
    let upstream = make_upstream(temp.path());
    let fork = make_fork(temp.path(), &upstream);
    add_upstream_commit(&upstream);

    sync_repo(&repo_row(1, &fork, &upstream), &mut Default::default()).unwrap();

    let repo = fsrs_core::git::GitRepo::open(&fork).unwrap();
    assert_eq!(
        repo.upstream_url().as_deref(),
        Some(upstream.to_str().unwrap())
    );
}
