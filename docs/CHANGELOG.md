# HackAI change log

This is the human-readable record of changes that affect users, deployments,
data collection, or the public API. Add an entry here in the same change that
ships it; do not rely on commit history as release notes.

## Unreleased

Includes migrations 0070-0074. Deploy the server before the CLI. Docker Compose
now requires `SESSION_SIGNING_KEY` and
`HACKAI_API_KEY_ENCRYPTION_KEY` in `.env`.

### Added

- The server calculates hours itself from each session's event times and types
  instead of accepting the CLI's totals. Imported history is included and still
  waits for admin review. Older CLIs keep working and are marked as
  client-reported; `HACKAI_REQUIRE_CREDIT_TIMELINES=1` stops crediting them.
- The CF-SoftKMS receipt also signs the calculated hours, and the program review
  export shows whether each session's stored hours still match it.
- Admins see five new signs of faked hours: evenly spaced activity, copied
  sessions, days over 16 hours, many hours without commits, and late uploads.
  The first three open a review case. None of them changes anyone's hours.
- Time Hackatime recorded for a tracked project counts toward credited time.
  Overlap with HackAI sessions and AI coding time are left out, and time from
  before tracking waits for admin review.
- Cowork sessions in the Claude desktop app count toward a tracked project when
  that project is the first folder attached to the session.

### Fixed

- Time in parallel sessions is credited once instead of once per session. Totals
  go down for people who run several agents at the same time.
- Recent commits are no longer missed when collection starts from the beginning
  of time.
- Claude desktop and Codex app sessions that run in a Git worktree count toward
  the project they branch from instead of being skipped.
- Admins can ban users and set cooldowns again; both always failed.
- Renaming a project no longer makes the next sync create a second one, and a
  merged project's folder keeps syncing to the project it was merged into.
- A deleted project returns when its folder syncs newer activity, instead of
  hiding that activity.
- API keys work again once a temporary ban ends.
- Banned users no longer appear on the leaderboard, and banned or shadow-banned
  users no longer have a public profile.
- Sign-in recovers by itself when Hack Club Auth changes its signing keys.
- Heartbeats from standard WakaTime plugins are accepted.
- Docker Compose passes the API the keys that sign-in and CLI pairing need, and
  visitors no longer share one rate limit.
- `hackai-auto-update` makes a backup first and installs `hackai-migrate`, so
  its updates can be rolled back. It also retries after a failed update.

## 0.4.11

Deploy the server, with migrations 0067-0069, before installing this CLI.

### Added

- `hackai update --check` reports whether a newer release exists.
- The background worker checks for a release once a day, shows one desktop
  notice per release on macOS and Linux, and restarts itself after an update.
- Program-level reviewers: admins can give someone access to a whole program.
- `hackai-migrate --undo-to`, `deploy/backup.sh` and `deploy/rollback.sh`.

### Changed

- The dashboard has a new theme and groups activity blocks into sessions unless
  four or more hours passed between them.
- Codex and Aider history is imported once more, to correct earlier counts.
- Evidence uploads send only new events.

### Fixed

- Damaged or overlong transcript records are skipped instead of stopping the
  whole import.
- Only prompts typed by a person count; injected context, subagent messages and
  Aider's own output no longer do.
- A Codex session seen by both hooks and import is no longer counted twice.
- Tracking continues after `git init` in an already tracked folder.
- Claude Code sessions started in a subfolder of the project are found.
- Gemini prompts sync.
- Merging projects requires owning both of them.
- The server Docker image builds again.

## 0.4.10

### Fixed

- Open Windows state-log handles with the access required by native file locks.
- Close the pause-history test database before deleting its temporary directory.

## 0.4.9

### Fixed

- Make the installer fixture assert the expected four download requests and
  fail explicitly on every shell, including CI.

## 0.4.8

### Fixed

- Stream large Codex rollout files record by record, so older history can be
  collected without allocating the entire transcript in memory.
- Accept the `awaiting_response` dialogue state in the redacted evidence API;
  this was causing valid evidence bundles to receive HTTP 422.

## 0.4.7

### Fixed

- Successful uploads from the primary offline queue are now removed from that
  queue instead of being misrouted to overflow cleanup and retried forever.
- Receipt signing retries transient Cloudflare edge blocks, throttling, and
  server errors, and logs safe request diagnostics for persistent failures.

## Unreleased

### Fixed

- Reject NUL bytes in WakaTime-compatible heartbeat text fields with HTTP 400,
  instead of surfacing a PostgreSQL text error as HTTP 500.
- CLI browser pairing now transfers the one-time installation credential to
  the polling CLI atomically, instead of consuming an approved pairing before
  the token could be returned.
- Project sync can use the local directory name for non-Git projects.
- Project summary aggregate queries handle PostgreSQL `SUM` values correctly.
- Browser authentication consistently uses the `__Host-hackai_session` cookie.

### Changed

- Dashboard-tracked projects register with one per-user background worker on
  macOS, Linux, and Windows. It collects, processes, and uploads each opted-in
  project every five minutes. Failed uploads stay in the existing local queue
  for retry. Existing per-project workers are migrated when the new worker is
  installed.
- The checkpoint nudge advances on each detected harness user prompt and
  defaults to every ten turns. It asks the agent for a constructive coaching
  note capped at 50 words; an explicit MCP call stores that note for upload.
- Opted-in coaching notes are synced to `user_feedback`. They are not raw
  transcripts, prompt excerpts, code, paths, or a scoring input.
- The CLI pairing handoff adds `cli_pairings.pending_token`. It is cleared when
  the CLI claims it; the durable API-key hash remains the only long-lived
  credential stored by the server.
- OIDC requests the Hack Club Auth `slack_id` scope and uses Cachet for an
  avatar when the identity provider has no picture claim.

### Deployment checklist

- Build API and web artifacts locally; do not build application artifacts on
  production.
- Run the relevant tests and `cargo clippy -- -D warnings` before deployment.
- Apply migrations before relying on a schema change, restart only the changed
  service, then health-check the local listener and public route.
- Record user-visible, security, collection, schema, and configuration changes
  in this file.
