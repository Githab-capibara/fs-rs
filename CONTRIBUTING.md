# Contributing to `fs-rs`

Thanks for helping. This project is a Rust desktop dashboard: it tracks the
upstream commits a fork is missing, rates them with a local model, and ports
them into the fork through a three-agent pipeline.

## Before you start

| Requirement | Why |
|-------------|-----|
| Rust 1.88 or newer | Workspace `rust-version` |
| Zig 0.15.2 | `egui_tty` builds the Ghostty VT engine with `zig build` |
| Git | The integration suites build real repositories |
| `cargo-deny` and `cargo-audit` | The dependency and advisory gates |
| `shellcheck` | The scripts under `scripts/` |
| `lychee` | The links of the Markdown files |

Install the Rust tools:

```bash
rustup component add rustfmt clippy llvm-tools-preview
cargo install cargo-deny cargo-audit
```

## The loop

Run the same gates as CI before every push:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo audit
python3 scripts/verify-docs.py
shellcheck scripts/*.sh
lychee --offline --no-progress --exclude-path target --exclude-path .git '**/*.md'
```

`cargo test --workspace` includes live suites. They skip themselves when the
external service is absent, but they fail when the service is present and
refuses the request — for example when the OpenCode provider quota is spent.
Run the deterministic suite while working:

```bash
cargo test --workspace --exclude fsrs-acp --exclude fsrs-ai \
  && cargo test -p fsrs-acp --lib --bins --test pipeline_mock \
  && cargo test -p fsrs-ai --lib --bins \
       --test prompt_conformance --test sonic_conformance
```

## The rules of the repository

1. **Test first.** A bug gets a failing regression test; a feature gets its
   acceptance test before the implementation.
2. **No test is deleted.** A suite may grow, shrink in runtime, or gain an
   explicit skip with a reason — it does not lose a case.
3. **The public API of the crates is deliberate.** `fsrs-core`, `fsrs-ai` and
   `fsrs-acp` are library crates. A new public item needs a reason that
   survives review.
4. **Every change updates the documentation.** Code, README, ADR and
   `scripts/verify-docs.py` have to agree.
5. **A decision gets an ADR.** The format is Michael Nygard's: context,
   decision, consequences, alternatives. See [the ADR index](docs/adr/README.md).
6. **The commit history stays readable.** Conventional commits:
   `feat:`, `fix:`, `refactor:`, `docs:`, `test:`, `chore:`, `perf:`, `ci:`.

## Where things live

| Area | Path |
|------|------|
| Domain, store, Git layer | `crates/fsrs-core` |
| Local decision model client | `crates/fsrs-ai` |
| Agent Client Protocol client and pipeline | `crates/fsrs-acp` |
| egui dashboard | `crates/fsrs-app` |
| Design notes and guides | `docs/design`, `docs/guides` |
| Architecture decisions | `docs/adr` |
| Measurements | `docs/benchmarks` |

Read [the documentation index](docs/README.md) before a large change. It
explains which document owns which question.

## Issues and pull requests

The repository uses the issue forms of GitHub: a **bug report** and a
**feature request**. Blank issues are closed, so the template carries the
information that makes a report actionable.

- A bug report needs the version, the area, the steps and the logs.
- A feature request needs the problem, the proposal and the alternatives.
- A security issue goes through the private channel of
  [SECURITY.md](SECURITY.md), never through an issue.

## Pull requests

1. Branch from `main`: `git switch -c feat/short-description`.
2. Make one coherent change, with its tests and its documentation.
3. Run the gates above.
4. Push the branch and open a pull request.
5. Describe **what changed**, **why**, and **how it was verified**. Link the
   ADR when the change records a decision.

## Reporting a security issue

Do not open a public issue. Read [SECURITY.md](SECURITY.md).

## License

`fs-rs` is MIT licensed. See [LICENSE](LICENSE).
