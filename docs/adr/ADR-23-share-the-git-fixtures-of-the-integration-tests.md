# 23. Share the Git fixtures of the integration tests

- **Status:** Accepted
- **Date:** 2026-12-05
- **Deciders:** @Githab-capibara
- **Related:** [ADR-04](ADR-04-mock-agent-as-a-test-double.md),
  [`crates/fsrs-core/tests/common/mod.rs`](../../crates/fsrs-core/tests/common/mod.rs)

## Context

The integration suites of `fsrs-core` build real Git repositories. The suite
of the git layer and the suite of the catalogue each carried their own copy of
the same helper functions:

* `git` — run a Git command inside a directory,
* `make_upstream` — create an upstream repository with one commit,
* `make_fork` — clone that upstream into a fork,
* the helper that adds the next upstream commit.

The copies had already drifted. The helper of the catalogue added a commit
with a body, while the helper of the git layer had two variants: one with a
body and one that advanced the tracked file. A change to the fixture had to be
made in every copy, and a test could silently lose the history it meant to
exercise.

The duplication was visible to the `shrink` MCP server as two groups of
repeated code. It was not a production-code duplication: it lived only in the
tests, but it was still drift waiting to happen.

## Decision

The shared fixtures live in one module,
[`crates/fsrs-core/tests/common/mod.rs`](../../crates/fsrs-core/tests/common/mod.rs).
Both integration suites import it.

The module exposes one function per concern:

* `git` — run a Git command and assert that it succeeded,
* `make_upstream` — create the upstream repository with its first commit,
* `make_fork` — clone the upstream into the fork,
* `add_second_upstream_commit` — add the commit with a body that the tests
  assert on,
* `add_upstream_commit` — add another commit by advancing the tracked file.

The last two helpers are separate because they produce different histories.
The tests that need a commit with a body assert on its summary and its body;
the tests that need many commits only need the count.

## Consequences

- **Easier:** A fixture is changed in one place, and both suites see the same
  repository layout. The `shrink` server no longer reports the duplicated
  helpers. The `shrink` scan of this pass records the drop from 16,410 to
  16,355 lines of the tree. The number of executed tests did not change:
  192 before the change, 192 after it.
- **Harder:** The integration suites depend on a module in `tests/common`, so
  a reader of one suite has to open the other file to see the fixture.
- **Given up:** The two suites cannot drift their fixtures apart on purpose.
  A suite that needs a different repository shape has to extend the shared
  module instead of copying it.
- **Migration:** none. The test bodies and their assertions did not change;
  only the location of the helpers did.

## Alternatives considered

- **Option A:** Keep one copy per suite. Rejected because the copies had
  already drifted, and the duplicated helpers were the main finding of the
  `shrink` scan.
- **Option B:** Move the fixtures into `fsrs-core` as public API. Rejected
  because they are test scaffolding, not domain behaviour, and a public
  fixture builder would freeze it into the public surface of the crate.
- **Option C:** Use a third-party Git fixture crate. Rejected because the
  fixtures are a handful of Git commands, and a dependency would cost more
  than the code it replaced.
