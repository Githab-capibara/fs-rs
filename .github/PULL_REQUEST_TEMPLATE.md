## What changed

<!-- One paragraph: the behaviour that changed, and for whom. -->

## Why

<!-- The problem this solves. Link the issue, or the ADR, when there is one. -->

## How it was verified

<!-- The commands that ran, and their result. -->

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo deny check`
- [ ] `cargo audit`
- [ ] `python3 scripts/verify-docs.py`
- [ ] `shellcheck scripts/*.sh`
- [ ] `lychee --offline --no-progress --exclude-path target --exclude-path .git '**/*.md'`

## Checklist

- [ ] The tests come first, and no test was deleted.
- [ ] The documentation, the README and the ADR agree with the code.
- [ ] The public API of the library crates was not changed by accident.
- [ ] The commit messages follow the conventional format.
