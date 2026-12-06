# fs-rs

[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![CI](https://github.com/Githab-capibara/fs-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Githab-capibara/fs-rs/actions/workflows/ci.yml)
[![cargo-deny](https://img.shields.io/badge/cargo--deny-audited-brightgreen?style=flat-square)](deny.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
[![GitHub](https://img.shields.io/badge/GitHub-Githab--capibara%2Ffs--rs-181717?style=flat-square&logo=github)](https://github.com/Githab-capibara/fs-rs)
[![OpenCode](https://img.shields.io/badge/agents-OpenCode%20ACP-purple?style=flat-square)](https://opencode.ai/)
[![Model: Foq](https://img.shields.io/badge/model-Foq%208B%20(local)-green?style=flat-square)](https://github.com/yohanargentina-oss/Foq)

**Desktop dashboard that tracks the upstream commits a fork is missing, rates
them with a local model, and ports them into the fork with a three-agent
pipeline.**

![The dashboard of fs-rs](docs/images/hero.png)

`fs-rs` is a standalone Rust application. It watches one or more forks of
upstream projects, shows every upstream commit that the fork does not have
yet, judges how critical and how complex each of them is, and — when the user
asks for it — ports the commit into the fork with an implementation agent, a
reviewer that runs the linters and a verifier that approves or rejects the
result.

Nothing leaves the machine: the ratings come from a local model, and the
agents are the ones that the user has already configured in OpenCode.

---

## Contents

| Guide | Purpose |
|-------|---------|
| [Getting started](docs/guides/01-getting-started.md) | Run the dashboard for the first time |
| [Configuration](docs/guides/02-configuration.md) | Every key of `config.toml` |
| [The local decision model](docs/guides/03-local-decision-model.md) | Install and run the Foq runtime |
| [Documentation](docs/README.md) | The decisions, the design notes and the benchmarks |
| [Contributing](CONTRIBUTING.md) | The development loop and the gates before a pull request |
| [Security](SECURITY.md) | How to report a vulnerability privately |
| [Issue templates](.github/ISSUE_TEMPLATE) | The bug report and the feature request of GitHub |

---

## What it does

### One strip, one table, one terminal

The window has four areas: a header, a horizontal strip with the tracked
repositories and the number of pending updates of each, the table of the
missing commits, and a real terminal on the right.

The table has three columns: the **criticality** on the left, the description
in the middle, the **complexity** on the right, and `Реализовать` at the end
of the row.

![The architecture of fs-rs](docs/images/architecture.svg)

### Ratings from a local model

Every commit is rated by [Foq](https://github.com/yohanargentina-oss/Foq), an
open-source decision model that runs on the GPU of the machine. Two schemas,
`criticality` and `complexity`, five lettered answers each. The
log-probabilities of the letters are calibrated with temperature scaling, so
the ratings can be compared between commits.

The model does nothing else. It never writes code and never talks to the
agents.

Where the model runs is decided by measurement, not by preference alone:
[Algorithm GPU-1](docs/adr/ADR-24-place-the-model-by-measuring-the-accelerator.md)
places the whole model on an accelerator when the memory that is left on it
holds the model, and on the CPU when it does not. An accelerator is a shared
resource — the desktop session, a browser and a game all hold memory on the
same card — so the header of the window says which device the model runs on and
why.

### One click to port a commit

`Реализовать` creates the branch `fsrs/implement/<short-sha>` and runs the
pipeline:

1. the **implementer** ports the upstream change,
2. the **reviewer** runs the fast linters — `cargo fmt --check`,
   `cargo clippy -- -D warnings`, `cargo test`, `shellcheck`, `oxlint`,
   `typos`, `cargo audit` or `cargo deny` — and fixes everything they report,
3. the **verifier** judges the result and approves or rejects it.

A rejection sends the feedback back to the *same* reviewer session, so the
reviewer keeps the context of its work. Only an approval merges the branch
into `main`, and the merge is a fast-forward.

Every agent is driven through the [Agent Client Protocol](https://agentclientprotocol.com),
so the pipeline survives a change of the agent and the sessions survive the
rework loop.

### A manual terminal

Clicking a commit opens a terminal that runs `opencode mini --model <model>`
with the model that the user picked from the models that OpenCode has
registered. It is a real pseudo terminal, not a log view.

---

## The measured numbers

60 real upstream commits of `sharkdp/fd`, rated by the local model on a
Quadro M4000M:

![The distribution of the ratings](docs/images/benchmark-distribution.svg)

| Metric | Value |
|--------|-------|
| Commits rated | 60, **0 failures** |
| Latency p50 / p95 | 8.9 s / 26.6 s |
| Criticality | 2 High · 40 Medium · 16 Low · 2 Trivial |
| Complexity | 15 Medium · 45 Easy |
| Confidence (median) | 0.46 criticality · 0.48 complexity |

The full report, with every commit, is in the
[benchmark report](docs/benchmarks/README.md).

The window of the dashboard, against a fork of `sharkdp/fd` that is 1450
commits behind its upstream — the table of the commits draws only the rows
that are visible, so the cost of a frame does not grow with the backlog:

| Metric | Value |
|--------|-------|
| The commits that are shown | 1450 |
| The median frame | **166 µs** (was 13.7 ms) |
| The table of the commits | **82 µs** (was 13.6 ms) |
| The slowest frame of a run | 9–22 ms — the one that paid for the fonts and the layout |

The measurement and the decision behind it are in
[ADR-19](docs/adr/ADR-19-draw-only-the-visible-rows.md) and in
[the benchmarks](docs/benchmarks/README.md).

The window is drawn when something happens and not while nothing happens: a
frame is asked for when the background moved forward or when the user
clicked, and an idle window asks for nothing at all.

| Metric | Value |
|--------|-------|
| The frames of an idle window | **0** — the processor of the machine is not spun |
| The poll of a busy window | one frame per 250 ms |

The decision behind it is in
[ADR-20](docs/adr/ADR-20-redraw-the-window-when-something-happens.md).

---

## Build

Rust 1.88 or newer, and **zig 0.15.2**: the terminal panel renders its output
with the Ghostty VT engine, and `libghostty-vt-sys` builds that engine with
`zig build`. Without it the workspace does not compile — the runner of the CI
installs zig for exactly this reason.

```bash
cargo build --release
cargo run -p fsrs-app
```

The build is offline-friendly once the dependencies are cached:

```bash
cargo build --release --offline
```

### The tuned build

The dashboard is built for the machine it runs on: the instructions of the
processor, one crate for the whole program, and a profile of the real work —
the commits of a real repository rated by the local model, and the missing
commits of a real fork listed:

```bash
FSRS_PGO_REPOSITORY=/path/to/repo FSRS_PGO_GIT_REPOSITORY=/path/to/fork \
    scripts/build-pgo.sh
```

The result is in `target/pgo/release/fsrs`. The script needs
`llvm-profdata` of the toolchain (`rustup component add llvm-tools-preview`).
See [ADR-11](docs/adr/ADR-11-build-for-the-machine.md).

The layout of the code can be laid out again by BOLT, with a profile of a real
run of the dashboard:

```bash
scripts/record-bolt-profile.sh target/pgo/release/fsrs
FSRS_PGO_BOLT_DATA=target/pgo/bolt.fdata scripts/build-pgo.sh --bolt
```

The measurement of it is in
[ADR-15](docs/adr/ADR-15-lay-the-code-out-again-with-bolt.md): the tool
works, and the time of the program is not in the code it moves.

## Test

```bash
cargo test --workspace --offline
```

The suite covers the domain, the git layer, the store, the prompt of the
model, the calibration, the ACP client against a mock agent, and the window
itself through `egui_kittest`. The tests that need a running agent or a
running model skip themselves when it is absent.

The live tests that do talk to a service take it one at a time: the decision
server runs with a single slot, and the agent tests share one provider
account. Without that, the requests of the tests would compete for the same
slot and starve each other's timeout.

| Suite | What it covers |
|-------|----------------|
| [`crates/fsrs-core/tests`](crates/fsrs-core/README.md) | The git layer and the catalogue against real repositories, with shared fixtures in `tests/common` |
| [`crates/fsrs-ai/tests`](crates/fsrs-ai/README.md) | The conformance of the prompt, the calibration, the live server |
| [`crates/fsrs-acp/tests`](crates/fsrs-acp/README.md) | The pipeline against the mock agent, the live OpenCode agent |
| [`crates/fsrs-app/tests/gui.rs`](crates/fsrs-app/README.md) | The window: the strip, the table, the picker, the pipeline |

## Continuous integration

[`.github/workflows/ci.yml`](.github/workflows/ci.yml) runs on every push and
every pull request:

| Job | What it runs |
|-----|--------------|
| Rustfmt | `cargo fmt --all --check` |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` |
| Tests | `cargo test --workspace` |
| Documentation | `python3 scripts/verify-docs.py` |
| Shell scripts | `shellcheck scripts/*.sh` |
| Documentation links | `lychee --offline --no-progress` over every Markdown file |
| cargo-deny | [`deny.toml`](deny.toml): the licences, the advisories, the duplicate versions and the sources of the dependency tree |
| cargo-audit | `Cargo.lock` against the RustSec advisory database: a new advisory against a pinned version fails the build |

The jobs that compile the workspace install zig 0.15.2 first: the terminal
panel renders its output with the Ghostty VT engine, which
`libghostty-vt-sys` builds with `zig build`.

The allow list of `deny.toml` is audited against `cargo metadata`: copyleft
and unlicensed crates fail the build. The three `unmaintained` advisories of
the D-Bus stack of the accessibility layer are ignored with a documented
reason — they arrive transitively through `eframe` and are notices, not
vulnerabilities.

The same gates run before every commit; [CONTRIBUTING.md](CONTRIBUTING.md)
lists the loop, and [SECURITY.md](SECURITY.md) explains how to report a
vulnerability privately.

## Screenshot

The picture above is the real window, rendered by the real code:

```bash
cargo run -p fsrs-app --example screenshot -- docs/images/hero.png
```

## Verify the documentation

Every number, every default and every link of this documentation is checked
against the code:

```bash
python3 scripts/verify-docs.py
```

## Architecture

| Crate | Content |
|-------|---------|
| [`fsrs-core`](crates/fsrs-core/README.md) | The domain: repositories, upstream commits, ratings, runs, the store, the git operations |
| [`fsrs-ai`](crates/fsrs-ai/README.md) | The client of the local Foq model: the schemas, the prompt, the calibration, the accelerators |
| [`fsrs-acp`](crates/fsrs-acp/README.md) | The ACP client, the prompts of the three agents, the pipeline, the mock agent |
| [`fsrs-app`](crates/fsrs-app/README.md) | The egui window, the background worker, the terminal panel |

The decisions behind them are recorded in the
[architecture decision records](docs/adr/README.md):

| ADR | Title |
|-----|-------|
| [ADR-01](docs/adr/ADR-01-horizontal-repository-strip.md) | Show the repositories in a horizontal strip |
| [ADR-02](docs/adr/ADR-02-opencode-mini-for-the-manual-terminal.md) | Run `opencode mini` in the manual terminal |
| [ADR-03](docs/adr/ADR-03-agents-only-through-acp.md) | Drive the agents only through the Agent Client Protocol |
| [ADR-04](docs/adr/ADR-04-mock-agent-as-a-test-double.md) | Keep the mock agent in the library |
| [ADR-05](docs/adr/ADR-05-foq-as-the-only-local-model.md) | Use Foq as the only local decision model |
| [ADR-06](docs/adr/ADR-06-context-fitted-prompts.md) | Fit every prompt into the window of the runtime |
| [ADR-07](docs/adr/ADR-07-serialize-the-live-tests.md) | Serialize the live tests of the external services |
| [ADR-09](docs/adr/ADR-09-commits-are-counted-once.md) | Count every commit once |
| [ADR-10](docs/adr/ADR-10-the-decision-server-is-asked-four-times.md) | Ask the decision server four times, not thirty |
| [ADR-11](docs/adr/ADR-11-build-for-the-machine.md) | Build the dashboard for the machine it runs on |
| [ADR-12](docs/adr/ADR-12-read-the-objects-as-fast-as-git-can.md) | Read the objects of a fork as fast as git can read them |
| [ADR-13](docs/adr/ADR-13-rate-the-commits-one-at-a-time.md) | Rate the commits one at a time |
| [ADR-14](docs/adr/ADR-14-keep-egui-036-while-the-terminal-widget-needs-it.md) | Keep egui 0.36 while the terminal widget needs it |
| [ADR-15](docs/adr/ADR-15-lay-the-code-out-again-with-bolt.md) | Lay the code out again with BOLT |
| [ADR-16](docs/adr/ADR-16-count-the-lines-of-a-commit-in-one-pass.md) | Count the lines of a commit in one pass |
| [ADR-17](docs/adr/ADR-17-write-only-the-rows-that-really-changed.md) | Write only the rows that really changed |
| [ADR-18](docs/adr/ADR-18-keep-the-statistics-of-the-commits-in-memory.md) | Keep the statistics of the commits in memory |
| [ADR-19](docs/adr/ADR-19-draw-only-the-visible-rows.md) | Draw only the visible rows of the table of the commits |
| [ADR-20](docs/adr/ADR-20-redraw-the-window-when-something-happens.md) | Redraw the window when something happens |
| [ADR-21](docs/adr/ADR-21-write-the-events-of-a-run-in-one-transaction.md) | Write the events of a run in one transaction |
| [ADR-22](docs/adr/ADR-22-write-the-big-bodies-with-sonic-rs.md) | Write the big bodies with sonic-rs |
| [ADR-23](docs/adr/ADR-23-share-the-git-fixtures-of-the-integration-tests.md) | Share the Git fixtures of the integration tests |
| [ADR-24](docs/adr/ADR-24-place-the-model-by-measuring-the-accelerator.md) | Place the decision model by measuring the accelerator |

## Contributing and security

- [CONTRIBUTING.md](CONTRIBUTING.md) — the development loop, the gates and the
  rules of the repository.
- [SECURITY.md](SECURITY.md) — how to report a vulnerability privately.

## License

MIT. See [LICENSE](LICENSE).
