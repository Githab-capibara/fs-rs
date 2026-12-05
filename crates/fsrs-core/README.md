# `fsrs-core`

The domain of `fs-rs`: repositories, upstream commits, ratings, runs, the
SQLite store and the git operations. No network protocol, no GUI and no model
lives here — the crate is the vocabulary every other crate speaks.

| Module | Content |
|--------|---------|
| [`lib`](src/lib.rs) | `Criticality`, `Complexity`, `UpstreamCommit`, `Repo`, `Assessment`, `Run`, `RunState`, `RunEvent`, `Config`, `GpuPreference`, `FoqProfile` |
| [`git`](src/git.rs) | The git layer: fetching the upstream branch, listing the missing commits, reading the diff, creating the branch and the fast-forward merge |
| [`catalog`](src/catalog.rs) | Which commits a fork is missing, computed from the two references |
| [`store`](src/store.rs) | The `rusqlite` connection: the schema, the upserts and the queries that persist the state of the dashboard |
| [`config`](src/lib.rs) | The `config.toml` reader, with every default and the validation |

| Test suite | What it covers |
|------------|----------------|
| [`tests/git_integration.rs`](tests/git_integration.rs) | The git layer against real temporary repositories: fetching, listing, branching, merging, the CRLF separators of commit messages |
| [`tests/catalog_integration.rs`](tests/catalog_integration.rs) | The catalogue against real repositories, including a fork that carries patches upstream does not have |
| [`tests/common/mod.rs`](tests/common/mod.rs) | The shared Git fixtures of the integration suites: the upstream, the fork and the new upstream commits |

| Tool | What it does |
|------|--------------|
| [`examples/revwalk-probe.rs`](examples/revwalk-probe.rs) | Measures the listing of the missing commits of a real fork: the graph walk, the diff, and the two options of git2 that the dashboard turns off |
| [`examples/repo-open-probe.rs`](examples/repo-open-probe.rs) | Measures the opening of a repository, the price of one commit of the backlog |

## Example

```rust
use std::path::PathBuf;

use fsrs_core::{Repo, catalog};

// Which commits does the fork miss?
let repo = Repo {
    id: 1,
    name: "fd".to_string(),
    path: PathBuf::from("/home/user/projects/fd"),
    upstream_url: "https://github.com/sharkdp/fd.git".to_string(),
    upstream_web: "https://github.com/sharkdp/fd".to_string(),
    main_branch: "master".to_string(),
    pending_commits: 0,
    last_fetched_at: None,
};
let missing = catalog::sync_repo(&repo, &mut Default::default())?;
```

`sync_repo` fetches the upstream branch, walks the commits that the fork's
main branch does not know, and returns the diff statistics that were computed
before out of the map it is given — a commit is immutable, so they are reused.

The crate depends on `git2` with the default features disabled and on the
bundled `rusqlite`, so a workspace build needs no system library beyond the
ones the toolchain and zig provide.

## Related documents

| Document | Purpose |
|----------|---------|
| [ADR-09](../../docs/adr/ADR-09-commits-are-counted-once.md) | Count every commit once |
| [ADR-23](../../docs/adr/ADR-23-share-the-git-fixtures-of-the-integration-tests.md) | The shared Git fixtures of the integration suites |
| [ADR-16](../../docs/adr/ADR-16-count-the-lines-of-a-commit-in-one-pass.md) | Count the lines of a commit in one pass |
| [ADR-17](../../docs/adr/ADR-17-write-only-the-rows-that-really-changed.md) | Write only the rows that really changed |
| [ADR-18](../../docs/adr/ADR-18-keep-the-statistics-of-the-commits-in-memory.md) | Keep the statistics of the commits in memory |
| [Benchmarks](../../docs/benchmarks/README.md) | The measured latency of the synchronisation |
| [ADR-06](../../docs/adr/ADR-06-context-fitted-prompts.md) | The context window of the runtime |
| [Configuration guide](../../docs/guides/02-configuration.md) | Every key of `config.toml`, as read by this crate |
| [Design note — the pipeline](../../docs/design/02-three-agent-pipeline.md) | The branch and the merge, as executed by `git.rs` |
