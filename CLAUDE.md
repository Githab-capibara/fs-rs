# CLAUDE.md

Project instructions live in [AGENTS.md](AGENTS.md). Read that file first.

Short version:


- Run the GitNexus impact analysis before editing a function, a class or a
  method. Never rename a symbol with find-and-replace.
- Run `node .gitnexus/run.cjs detect-changes --scope all --repo .` before every
  commit.
- Write the test first, then the code, then run the tests, then the linters.
- Never delete a test. Never weaken a gate to make it green.
- Update the documentation with every change: code, README, ADR and
  `scripts/verify-docs.py` have to agree.
- Run `shellcheck scripts/*.sh` and `lychee --offline` over the Markdown
  files.
- Use `shrink` MCP to find dead code and duplicated code, and keep the public
  API of the library crates unless a deliberate decision removes it.
