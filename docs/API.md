# HackAI API Documentation

## Base URL
- **Development**: `http://localhost:3000`
- **Production**: `https://hackai.crabby605.hackclub.app`

## Interactive API Reference

An interactive Scalar reference is served by the API:

- **Development**: `http://localhost:3000/docs` (OpenAPI at `/api/openapi.json`)
- **Production**: `https://hackai.crabby605.hackclub.app/docs` (OpenAPI at `/api/openapi.json`)

The OpenAPI document is hand-maintained (`crates/server/openapi.json`); it does not yet cover the dispute, YSWS program, Slack status, and some admin endpoints. This file lists them.

## Authentication
All authenticated endpoints require a session cookie (HttpOnly, SameSite=Lax), set via `/auth/callback` after Hack Club OIDC login. HTTPS uses `__Host-hackai_session` with `Secure`; local HTTP development uses `hackai_session` without `Secure`.

## Endpoints

### Auth

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/auth/login` | Public | Start Hack Club OIDC login. Query: `continue=/path` |
| GET | `/callback`, `/auth/callback` | Public | OIDC callback, sets session cookie |
| GET | `/healthz` | Public | Health check (plain text "ok") |
| GET | `/api/v1/health` | Public | Detailed health status (version, components, uptime) |
| GET | `/.well-known/trackertracker.json` | Public | Anonymous totals of credited human time for the TrackerTracker leaderboard |

The TrackerTracker document reports total credited human hours, the last seven days, and the number of contributing accounts. It omits project names, account identifiers, agent runtime, and time awaiting authenticity review. The response is cached for ten minutes.

### User

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/me` | Session | Current user profile |
| POST | `/api/v1/me/profile` | Session | Update profile (body: `{username, profile_public, leaderboard_opt_out, country_code?}`) |
| POST | `/api/v1/me/username` | Session | Claim a username when `needs_username` is set (see [First login](#first-login)) |
| GET | `/api/v1/me/username-availability/{username}` | Session | Check if username available |
| GET | `/api/v1/me/api-key` | Session | Check whether an API key exists and whether encrypted recovery is available |
| POST | `/api/v1/me/api-key/reveal` | Session | Retrieve the current key for copying; response is no-store and requires the session cookie |
| POST | `/api/v1/me/api-key` | Session | Create an additional API key; existing keys remain active |
| POST | `/api/v1/me/upload-key` | Bearer API key | Enroll an ML-DSA-65 public key to enable signed uploads for this credential |
| GET | `/api/v1/me/devices` | Session | List this account's active CLI/API credentials and last use |
| GET | `/api/v1/me/data-export.tar` | Session | Download a self-contained HTML report and JSON archive of the account data used for HackAI dashboards and reviews |

#### API key storage

API keys are hashed for authentication and stored in an encrypted form only to support later copying by the account owner. Configure `HACKAI_API_KEY_ENCRYPTION_KEY` as a base64-encoded 32-byte AES-256 key in the server's private environment (generate with `openssl rand -base64 32`). Keep this value outside source control and back it up securely. Existing keys issued before encrypted recovery cannot be reconstructed; an account owner can create an additional key if needed. Creating or pairing a key never revokes existing keys. The reveal endpoint is owner-only, requires the account owner's browser session, rejects bearer authorization, and sets `Cache-Control: private, no-store`. Admins have no API to read, copy, or rotate another user's API key.

### Dashboard

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/dashboard/stats` | Session | Last-24h stats, mean PESDO when available; habit labels are null until synced |
| GET | `/api/v1/dashboard/insights` | Session | Insights (harness, language, active day, PESDO) |
| GET | `/api/v1/dashboard/snapshot` | Session | All-time tracked totals, hook-captured prompt count, writing/reading/waiting seconds, tokens, subagent calls, and feedback |
| GET | `/api/v1/dashboard/usage?from_ms=…&to_ms=…&timezone_offset_minutes=…` | Session | Date-range totals, daily human/agent activity, per-harness and per-project usage, languages, and latest/previous session comparison. The prompt count sums captured turns for sessions that started within the selected range. Date-bounded daily rollups span the selected range (up to 366 days) independently of the detail cap; all-time requests return the latest 30 daily rollups. Includes up to 1,000 chronological session points with project, harness, title, human/agent seconds, human-only credit, and Hacker Score; project totals include `session_count`. Today also includes hourly active-heartbeat minutes (a separate activity measure, not credited session seconds); omit both bounds for all-time totals. Session titles are included; prompt and transcript content is not. |
| GET | `/api/v1/coach` | Session | Privacy-safe coaching patterns from opt-in derived evidence; never returns prompt text |
| GET | `/api/v1/risk-findings` | Session | Always-on integrity review signals; signals are not a fraud decision |
| GET | `/api/v1/rollups` | Session | Daily rollups for user |
| POST | `/api/v1/rollups/compute` | Session | Trigger rollup computation |

### Projects

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/projects?sort=time_desc` | Session | List projects; sort by time, last worked, or name in either direction |
| DELETE | `/api/v1/projects/{id}` | Session | Soft-delete project. Syncing activity newer than the deletion restores it |
| PATCH | `/api/v1/projects/{id}` | Session | Update project name or Git URL. A renamed project keeps receiving syncs from its folder |
| GET | `/api/v1/projects/{id}/detail` | Session owner or admin | Project totals and last 60 daily rollups |
| GET | `/api/v1/projects/{id}/episodes` | Session owner or admin | Last 100 episodes for project |
| GET | `/api/v1/projects/{id}/hackatime` | Session owner or admin | Hackatime time for this project: `status` (`checking`, `ok`, `private`, `not_found`, `no_slack_id`, `banned`, `unavailable`), `total_seconds`, `credited_seconds`, and `pending_review_seconds`. Starts a refresh when the last one is over an hour old |
| GET | `/api/v1/projects/by-name/{name}/detail` | Session | Project totals by name |
| GET | `/api/v1/projects/by-name/{name}/episodes` | Session | Last 100 episodes for named project |
| POST | `/api/v1/projects/merge` | Session | Move the source project's sessions into the target, then delete the source. Later syncs from the source folder go to the target (body: `{source_project_id, target_project_id}`); both must belong to the caller |

### Project disputes

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/disputes/projects` | Session | Projects the owner, assigned reviewer, or admin can discuss |
| GET | `/api/v1/disputes` | Session | Recent clarification threads for projects the caller may access |
| POST | `/api/v1/disputes` | Admin or assigned reviewer | Raise a time or data discrepancy for a project (body: `{project_id, subject, message}`) |
| GET | `/api/v1/disputes/{id}/messages` | Session | Read messages for an accessible project thread |
| POST | `/api/v1/disputes/{id}/messages` | Session | Reply to an accessible project thread (body: `{message}`) |
| POST | `/api/v1/disputes/{id}/resolve` | Admin or assigned reviewer | Mark a project clarification thread resolved |

Threads are scoped to a project. Access is limited to its owner, an admin, or a reviewer assigned to that project while the owner has enabled sharing. Messages are plain text; no prompts, source code, file paths, or raw harness output are attached automatically. Owner replies ask the reviewer to respond; reviewer or admin replies ask the owner to respond.

### Annotations

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| POST | `/api/v1/annotations` | Session | Create advisory annotation (body: `{session_key, label, evidence}`) |

### Episodes

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/episodes?limit=20&offset=0` | Session | Page through episodes with a limit of 1–50. With `grouped=true`, the limit is 1–51 sessions and each match returns its activity blocks. Blocks from one harness session form a single session unless 4 or more hours passed between them; they share a `session_group`. Optional `q` matches project, harness, session title, or review state. |
| GET | `/api/v1/episodes/{id}/improvement` | Session owner | Per-turn self-improvement narrative and Hacker Score delta, with advisory annotations and opted-in feedback attached to matching turns. `project_feedback` lists up to 10 recent project feedback entries not linked to any turn. Shows whether advisory annotations are applied or still awaiting verification; omits raw prompts, event IDs, source code, and tool output. |
| GET | `/api/v1/struggles` | Session | Struggle days with human/agent/struggle breakdown |

### Leaderboard

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/leaderboard` | Public | Top 100 opted-in users by recorded human activity (`human_seconds`) |

### Public Profiles

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/users/{username}` | Public | Public profile (username, display_name, avatar, country) |
| GET | `/api/v1/users/{username}/stats?project=…` | Public | Statistics for the GitHub README card, for the account or one project. Returns 404 when nothing is shared publicly |
| POST | `/api/v1/stats-card-referrals` | Public | Count a stats card visit (body: `{source}`); stores only a daily total per source |

### Admin (requires `is_admin=true`)

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/admin/insights` | Admin | System-wide stats |
| GET | `/api/v1/admin/pre-init-reviews` | Admin | List pre-initialization sessions whose candidate human-time credit is held for review |
| POST | `/api/v1/admin/pre-init-reviews/{id}/approve` | Admin | Approve a pending session and restore only its candidate human-time credit (body: `{reason}`) |
| POST | `/api/v1/admin/pre-init-reviews/{id}/reject` | Admin | Reject a pending session and permanently retain zero credit (body: `{reason}`) |
| GET | `/api/v1/admin/users` | Admin | List all users (with query: `q`, `limit`) |
| GET | `/api/v1/admin/users/{id}` | Admin | User detail (projects, recorded activity credit, commit claims/GitHub state, installations, hardware hashes) |
| GET | `/api/v1/admin/users/{id}/understanding` | Admin | Detailed derived session classifications and aggregate staff-only user understanding; never includes raw prompts, replies, code, paths, or tool output |
| GET | `/api/v1/admin/users/{id}/projects` | Admin | User's projects with rollup stats |
| GET | `/api/v1/admin/users/{id}/time-export` | Admin | Paginated derived session times for external dashboards |
| GET | `/api/v1/admin/review/{user_id}?project_id=…&after_id=…&limit=100` | Admin | Versioned, paginated verification export with account visibility, aggregate time totals, and derived session times; access is audit logged |
| GET | `/api/v1/admin/users/{id}/feedback` | Admin | Latest 50 opted-in coaching notes with project identity and matched session when available |
| GET | `/api/v1/admin/activity` | Admin | Recent activity feed (query: `limit`) |
| POST | `/api/v1/admin/users/{id}/ban` | Admin | Ban user (body: `{until?}`, an ISO 8601 time; omitted means indefinitely). An invalid time returns `422` |
| POST | `/api/v1/admin/users/{id}/unban` | Admin | Unban user |
| POST | `/api/v1/admin/users/{id}/shadow-ban` | Admin | Hide a user from public profile and leaderboard results |
| POST | `/api/v1/admin/users/{id}/unshadow` | Admin | Restore public visibility after shadow ban |
| POST | `/api/v1/admin/users/{id}/cooldown` | Admin | Set ingest cooldown (body: `{until}`, an ISO 8601 time). An invalid time returns `422` |
| POST | `/api/v1/admin/hardware-ban` | Admin | Flag syncs presenting an observed SHA-256 hardware digest for review; uploads continue (body: `{sha256_hash}`) |
| DELETE | `/api/v1/admin/hardware-ban` | Admin | Remove the hardware review flag (body: `{sha256_hash}`) |
| POST | `/api/v1/admin/users/{id}/admin` | Admin | Grant/revoke admin role (body: `{is_admin}`) |
| GET | `/api/v1/admin/sessions` | Admin | Session integrity review (query: `limit`) |
| GET | `/api/v1/admin/harness-integrity` | Admin | Harness hook integrity review (query: `limit`) |
| GET | `/api/v1/admin/audit-log?limit=100&after_id=…` | Admin | Account access and moderation log |
| GET | `/api/v1/admin/stats-card-sources` | Admin | Stats card visits by source for the last 30 days |

Sessions whose start time predates the project’s first successfully received HackAI sync are kept in the admin-only pre-initialization queue with zero credit. An admin approval restores the session’s stored candidate human-time credit; agent runtime remains excluded. Older projects use their earliest recorded batch as the initialization boundary.

### Admin time export

Call `GET /api/v1/admin/review/{user_id}?limit=100` with an admin session or
`Authorization: Bearer <admin-api-key>` from your verification dashboard backend.

Use `next_after_id` as `after_id` to fetch the next page. Optionally set
`project_id` to scope both totals and sessions. The payload intentionally omits
prompt text, transcript contents, local paths, and raw tool output. Keep the API
key on a trusted backend; an admin API key carries the account's full permissions.

The response contains `user_id`, `sessions`, and `next_after_id`. Session rows
include an ID, project ID, harness, start and end times in Unix milliseconds,
credited seconds, recorded human and agent seconds, and the stored activity
breakdown. Pass `next_after_id` as `after_id` until the cursor is null. Use
`project_id` to restrict the export to one project. The page limit is 500.
Resume from the beginning to pick up changes to previously exported sessions.

Time records contain derived metrics. Reviewers can use the existing admin
evidence endpoints for redacted bundles the user opted to share.

### CLI Pairing (OAuth 2.0 Device Flow)

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| POST | `/api/v1/cli/pairings` | Public | Start pairing (returns device_code, user_code) |
| POST | `/api/v1/cli/pairings/complete` | Session | Approve pairing (body: `{code}`), returns `{status}`. The token goes only to the polling CLI |
| POST | `/api/v1/cli/pairings/status` | Public | Poll for token (body: `{device_code}`), returns `{status, token?}` |

### Sync (CLI)

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| POST | `/api/v2/upload` | Session or Bearer token | Canonical CLI sync endpoint, including bounded derived session-turn traces |
| POST | `/api/v2/upload/bulk` | Session or Bearer token | Up to 20 independently idempotent sync batches; returns ordered per-batch results |
| POST | `/api/v1/sync` | Session or Bearer token | Backward-compatible legacy alias; returns `Deprecation`, `Warning`, and successor-version `Link` headers |
| POST | `/api/v1/upload` | Session or Bearer token | Backward-compatible legacy upload; returns `Deprecation`, `Warning`, and successor-version `Link` headers |
| POST | `/api/v1/evidence-bundles` | Session or Bearer token | Opt-in redacted event-level evidence bundle; raw prompt text, code, paths, and tool output are rejected |
| GET | `/api/v1/evidence-bundles` | Session or Bearer token | Caller’s redacted evidence-bundle provenance summaries |
| GET | `/api/v1/evidence-bundles/{bundle_id}` | Session or Bearer token | Caller’s derived event records and provenance |
| GET | `/api/v1/admin/users/{id}/evidence-bundles` | Admin | Reviewer view of a user’s redacted provenance summaries |
| GET | `/api/v1/admin/users/{id}/evidence-bundles/{bundle_id}` | Admin | Reviewer view of a redacted evidence packet |
| GET | `/api/v1/admin/users/{id}/risk-findings` | Admin | Integrity review signals and any recorded admin decision. Includes signals users do not see: `regular_timeline`, `copied_timeline`, `very_long_day`, `hours_without_commits`, `late_upload`. The first three also open a review case after a sync, at most one per month each |
| POST | `/api/v1/admin/users/{id}/fraud-review` | Admin | Record `confirmed_fraud`, `not_fraud`, or `insufficient_evidence` with reviewer identity and timestamp |
| GET | `/api/v1/policy/skill` | Public | Server’s canonical annotation policy (SKILL.md) |

For upload proof, the pairing request can include `X-HackAI-Upload-Key` with
the standard Base64 encoding of a raw 1952-byte ML-DSA-65 public key. Browser
approval binds that key to the issued credential and `GET /api/v1/me/api-key`
reports whether the active credential has upload signing enrolled. A client
holds the private key locally and signs the exact request bytes sent to
`/api/v2/upload`, `/api/v2/upload/bulk`, or `/api/v1/evidence-bundles`. `X-HackAI-Upload-Signature` is standard Base64 over the UTF-8
message `hackai-upload-v3\n<HTTP method>\n<API path>\n<token SHA-256 hex>\n<body SHA-256 hex>`. The method and route are part of the signature, so a signature cannot be replayed against another API route. ML-DSA-65 signatures are 3309 bytes before Base64 encoding. A signed batch
ID is required; reusing it with changed bytes returns `409`. Signed uploads are
required by default. Operators can temporarily set
`HACKAI_REQUIRE_SIGNED_UPLOADS=0` to allow legacy unsigned credentials during a
migration. Required-signature mode also uses the configured CF-SoftKMS signer
for server receipts. If data is committed but receipt signing is unavailable,
`/api/v2/upload` returns the normal sync acknowledgement with
`upload_receipt_status: "pending"` and a generic `upload_receipt_error`; the
CLI retains that same idempotent batch and retries it. This avoids reporting a
committed upload as an ambiguous HTTP failure. A bulk request signs the exact
bulk request body and the `/api/v2/upload/bulk` path; each member batch keeps
the usual validation and idempotency. Deprecated v1 upload routes sign their
exact request path and body. See the CLI guide for the receipt format and
limitations.

`device_verified: true` means the request was signed by the private key paired
with that API credential. It does not prove the activity source, physical
device, or time claim is genuine. `upload_receipt` is a second signature over
the server's accepted-upload claim, produced by the server's ML-DSA-65 KMS key;
it establishes that the server accepted those exact body bytes. Device public
keys are stored with API credentials in the HackAI database. CF-SoftKMS holds
the server receipt key, not users' private keys. Both device upload proofs and
server receipts use post-quantum ML-DSA-65. Existing Ed25519 device enrollments
are cleared by the migration and must be paired again.

#### Calculated time and its proof

Each episode can carry `credit_timeline`: `[[milliseconds since started_at, code], ...]`
in time order, at most 50,000 entries, with codes `0` human prompt, `1` human
edit, `2` human commit, `3` last agent event before the next prompt, and `4`
automated prompt. When it is present the server calculates human, agent, and
credited time from it and ignores the totals in the request. A session that ends
more than five minutes in the future gets no time until a later sync. Episodes
without a timeline, from older CLIs, keep the client's totals and are marked
`client`. Set `HACKAI_REQUIRE_CREDIT_TIMELINES=1` to give those no time.

The server writes one statement per calculated session, a JSON array of
`["hackai-credit-v1", "account-time-v1", user id, session key, start, end, timeline SHA-256, human, agent, credited, overlap]`.
Overlap is the human time left out because another of the person's sessions already
has it, so human plus overlap is what the timeline alone gives.
The credited value is the one calculated before any review decision, so approving
or rejecting imported history does not change the proof. The receipt claims gain
`credit: {rule, sessions, proof_sha256}`, where `proof_sha256` is the SHA-256 of
the statements' SHA-256 hex values joined by newlines. The CF-SoftKMS key signs
the receipt, so anyone with its public key can check the hours later. This shows
what the server calculated and that it has not changed since. It does not show
that the events themselves happened.

### SSE

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/sse` | Session | Server-Sent Events stream |

### Native Events (WakaTime compatible)

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| POST | `/v1/events` | Bearer token | Native event ingest |
| POST | `/api/hackatime/v1/users/current/heartbeats.bulk` | WakaTime Basic API key or HackAI Bearer token | WakaTime heartbeat bulk; Basic auth is base64 of the raw HackAI API key. Accepts 1–100 heartbeats, each with a numeric `time`. Without a `dedupe_key`, identical heartbeats are stored once. Returns `{responses}` with a status per heartbeat |

---

## Sync Payload

```json
{
  "remote_url": "https://github.com/owner/repo.git",
  "head_sha": "0123456789abcdef0123456789abcdef01234567",
  "commits": [{
    "sha": "0123456789abcdef0123456789abcdef01234567",
    "tree_hash": "0123456789abcdef0123456789abcdef01234567",
    "committed_at_millis": 1699999999000,
    "files_changed": 3,
    "lines_added": 40,
    "lines_deleted": 5
  }],
  "annotations": [
    {"session_key": "...", "label": "debugging", "evidence": "..."}
  ],
  "episodes": [
    {
      "formula_version": 1,
      "started_at": 1699999999000,
      "ended_at": 1700000000000,
      "session": "session-key",
      "attempts": 3,
      "distinct_signatures": ["sha256..."],
      "files_touched": ["src/main.rs"],
      "human_edit_seconds": 1800,
      "agent_edit_seconds": 7200,
      "resolved": true,
      "credited_seconds": 5400,
      "buckets": [{"evidence_ids": ["evt-1", "evt-2"]}],
      "transcript_turns": [{
        "event_id": "evt-1",
        "user_act": 3,
        "act_confidence_permille": 500,
        "new_information": 3,
        "prompt_length_bucket": 2,
        "fullcaps": false,
        "answers_question": false,
        "agent_state": 4,
        "verification": 0,
        "files_changed_bucket": 0,
        "tool_errors": 0,
        "reason_codes": ["EXPLANATION_EMITTED"]
      }]
    }
  ]
}
```

`transcript_turns` categorical fields accept either the snake_case label
(`"steer"`, `"edited_green"`, `"green"`, `"high"`) or the stable numeric wire
code (`3`, `4`, `0`, `3`). The code tables are `hackai_schema::transcript_code`;
append new codes, never renumber existing ones. Servers decode codes to labels
for dashboard and export responses, while storing the four fixed vocabularies
as compact `SMALLINT` codes in the database. Existing text rows are converted
by migration `0066_compact_transcript_codes.sql`; reason codes remain strings.

---

## Response Format

Success includes `annotations_synced`, `episodes_synced`, `transcript_turns_synced`, `prompt_events_synced`, `harness_events_synced`, `token_usage_synced`, `prompt_metrics_synced`, and `user_feedback_synced` counts, plus the project ID and review/gating fields. These acknowledgement counts let the CLI retain unconfirmed records for retry.

When a submitted device digest is flagged, sync still succeeds and
`hardware_review_required` is `true`; an admin review case is opened.

The CLI sends at most 100 commits from the last seven days, without messages,
authors, paths, or code. On each new sync batch the server checks the submitted
HEAD through GitHub. O is 1000 only when the repository is public and GitHub
confirms that HEAD; otherwise it is 0 and the response includes a reason.
GitHub outages retain the claims but do not grant gated credit. Client commit
times are claims, never server-observed push times. Set optional `GITHUB_TOKEN`
on the server to raise API rate limits.

Errors use appropriate HTTP statuses; most status-only failures have an empty body, while structured API errors use `{ "error": "message" }`.

---

## First login

`GET /api/v1/me` includes `needs_username` when a new account's Slack nickname is already taken. To claim a replacement, send `POST /api/v1/me/username` with `{"username":"your-name"}`. It requires a signed-in account awaiting a username and returns `204` on success, `400` for an invalid name, or `409` on conflict.

## YSWS program review

Projects can be linked to a program from Hack Club’s shared YSWS Programs API in project settings or by an admin. The server refreshes the public catalog every five minutes and keeps a local cache so existing project IDs and reviewer assignments remain stable if the upstream API is unavailable. Admins can force a refresh at `/admin/programs`. Linking a project does not share it with reviewers. The owner must separately opt in to share derived session summaries; prompts, source code, file paths, and tool output are not exposed by these endpoints. Admins add reviewers to a program by Slack ID or username. A program reviewer can see every opted-in project in that program, and cannot use these endpoints to inspect other projects or account-wide data. Older assignments to individual projects still work. The general account review export at `/api/v1/admin/review/{user_id}` is admin-only.

All endpoints require the account session or a bearer API key:

| Method | Endpoint | Access |
|---|---|---|
| GET | `/api/v1/ysws/program-catalog` | Signed-in user; list current programs to select for an owned project; refreshes from the shared directory when cache is older than five minutes |
| GET | `/api/v1/ysws/programs` | Reviewer or admin; reviewers see their assigned programs, admins see all programs |
| GET | `/api/v1/ysws/programs/{slug}/projects` | Reviewer or admin; opted-in projects only, limited to assigned programs and projects for reviewers |
| GET | `/api/v1/ysws/programs/{slug}/users/{username-or-slack-id}/stats` | Assigned reviewer or admin; Hackatime-shaped `data.total_seconds` and project totals |
| GET | `/api/v1/ysws/programs/{slug}/users/{username-or-slack-id}/review` | Assigned reviewer or admin; paginated derived activity blocks; blocks sharing a `session_id` belong to one session |
| POST | `/api/v1/admin/ysws/programs/{program_id}/reviewers` | Admin; add a reviewer to a program (body: `{reviewer}`, a Slack ID or username) |
| DELETE | `/api/v1/admin/ysws/programs/{program_id}/reviewers/{reviewer_id}` | Admin; remove a program reviewer |
| GET | `/api/v1/admin/ysws/programs?refresh=true` | Admin; programs, projects, reviewers, and users for the admin page; `refresh` reloads the shared catalog |
| PUT | `/api/v1/admin/projects/{project_id}/ysws-program` | Admin; link or unlink a project (body: `{program_id}`, or `null`); a change clears review consent |
| PUT, DELETE | `/api/v1/admin/ysws/programs/{program_id}/projects/{project_id}/reviewers/{reviewer_id}` | Admin; add or remove a reviewer for one project |
| GET | `/api/v1/admin/ysws/review-access-log` | Admin; program-review reads |

`total_seconds` and `credited_seconds` represent human time that HackAI currently credits. `human_seconds` and `agent_seconds` are provided separately. This API exports HackAI's derived session summaries, not raw Hackatime heartbeat records. Review exports use `schema_version: 1`, `sessions`, and `next_after_id`; pass `after_id` to fetch the next page. Each session has `credit` with a `status`, the signed `statement`, its `timeline`, and a `proof_id` into `credit_proofs`. Status is `client_reported` (older CLI), `hackatime` (counted from Hackatime, not covered by a KMS proof), `unsigned` (no KMS receipt yet), `signed` (the stored hours match the signed statement), or `mismatch` (they were changed after signing). `signed` compares stored values; verify the receipt's signature with the KMS public key for an independent check. Admin program assignments and reviewer scopes are managed at `/admin/programs`; program records themselves come from the shared Hack Club catalog and are not created locally.

Users can copy their own API key from Settings. Admins cannot read or issue another user's key. Keys are encrypted for owner-only recovery while a hash is used for authentication. Creating a key or signing into another computer leaves all existing keys active. HackAI does not remotely revoke API keys or sign out selected devices. `hackai logout` removes credentials only from that computer and never changes server-side keys. Treat copied values like passwords.

Only Admin Pro Max accounts (`is_ultra_admin`) can grant or remove admin access. Account access and moderation actions are available in the admin audit log: `GET /api/v1/admin/audit-log?limit=100&after_id=...`. Entries identify the actor, target, action, details, timestamp, request IP, and user agent where available. Opening an account review records an `open_user_account` event. Program-review reads are independently recorded in `GET /api/v1/admin/ysws/review-access-log?limit=100&after_id=...` with reviewer, program, project, account, timestamp, IP, and user agent.

## Slack status

Slack status updates are optional and require the user to authorize HackAI's Slack app. Configure `SLACK_CLIENT_ID`, `SLACK_CLIENT_SECRET`, `HACKAI_PUBLIC_URL` (HTTPS), and `HACKAI_SLACK_TOKEN_ENCRYPTION_KEY` (base64-encoded 32-byte AES-256 key). Add `{HACKAI_PUBLIC_URL}/api/v1/me/slack/callback` as an OAuth redirect URL and request user scope `users.profile:write`. Each account stores only its own encrypted Slack user token. `GET /api/v1/me/slack/status` reports configuration and connection state, `GET /api/v1/me/slack/connect` starts OAuth, and `POST /api/v1/me/slack/disconnect` removes the token. After a recent project sync, HackAI sets `Working on <project> since <elapsed time>`, such as `Working on HackAI since 2h 15m`; Slack automatically expires the status after two hours. Disconnecting stops future updates.

## Rate Limits

The API applies the following limits per 60-second window. Limits are per API process.

The client IP comes from `X-Forwarded-For` only when the request arrives from a proxy on the same host, or from any proxy when `HACKAI_TRUST_PROXY=1`. Set that only if clients cannot reach the API directly; Docker Compose sets it. Behind another proxy, such as the Hack Club edge, also set `HACKAI_EDGE_PROXIES` for Caddy (see `deploy/Caddyfile`), or all visitors share one limit.

| Request group | Per client IP | Across all clients |
|---|---:|---:|
| Login, pairing creation, and API key rotation | 30 | 600 |
| Pairing status polling | 120 | 2,400 |
| Sync, evidence uploads, and heartbeat ingest | 120 | 2,400 |
| Stats card referral submissions | 30 | 600 |
| Other API requests | 300 | 6,000 |

Rate-limited responses return HTTP `429`, a `Retry-After` header in seconds, and a JSON `retry_after_seconds` field. Existing per-user ingest cooldowns also apply.


### Evidence integrity receipts

Set `HACKAI_EVIDENCE_SIGNING_KEY` to a dedicated random secret of at least
32 bytes before enabling receipts. New evidence uploads return a server-signed
receipt covering the account ID, bundle ID and SHA-256 digest of derived event
records. Keep the same key to verify historical receipts. Unsigned legacy
bundles remain readable. A verified receipt confirms stored event integrity
since ingestion. Event provenance and hardware fingerprints are client claims.
