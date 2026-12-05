# Security policy

## Supported versions

`fs-rs` is a pre-1.0 application. Fixes land on `main` and in the next
release. There are no long-term support branches.

| Version | Supported |
|---------|-----------|
| `main` | Yes |
| Latest release | Yes |
| Older releases | No |

## Reporting a vulnerability

Report privately through GitHub Security Advisories:

1. Open <https://github.com/Githab-capibara/fs-rs/security/advisories/new>.
2. Describe the issue, the version or commit, and the steps to reproduce it.
3. Give the impact: what an attacker gains, and what they need to do it.
4. Do not open a public issue for an unfixed vulnerability.

You will get an acknowledgement within seven days. Fix and disclosure are
coordinated with the reporter.

## What counts as a security issue

This project runs local agents against local repositories, reads files inside
the roots the user opened, starts processes, and stores state in SQLite.

Reportable:

* a file read or a write outside the roots the user opened,
* a command injection through a repository path, a commit message, an agent
  answer, or a configuration value,
* an agent prompt that reaches outside its allowed roots,
* a leak of a secret through the database, the logs, or an error message,
* a bypass of the permission requests of the Agent Client Protocol,
* an unsafe deserialization of an answer of the local model or of an agent.

Not reportable:

* a crash of the dashboard without an impact on the data or on the isolation
  of the roots,
* a rating that is wrong or a model that is slow,
* the quota of the provider of the agent, unless the client leaks the key or
  bypasses the limit on purpose,
* a weakness of the local model itself, unless `fs-rs` bypasses its boundary.

## The boundary the client keeps

The rules the code follows:

* the agent may read and write only inside the directories the user opened;
* every request for a permission is answered according to the policy of the
  run, and the choice is visible in the log;
* the terminal commands are split into a program and its arguments, and never
  through a shell;
* the database writes go through prepared statements;
* the errors shown to the user do not carry the paths of the secrets or the
  keys.

## What to include

* the version or the commit hash,
* the repository layout that triggers it, if the layout matters,
* the steps, with the exact commands,
* the expected behaviour and the observed behaviour,
* the impact, and whether the issue needs the user to open a malicious
  repository.

## What happens next

1. The issue is reproduced and confirmed.
2. A fix is written with a regression test.
3. The fix lands on `main` behind a release note.
4. The reporter is credited, unless anonymity is requested.
