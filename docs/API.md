# HackAI API Documentation

## Base URL
- **Development**: `http://localhost:3000`
- **Production**: `https://hackai.crabby605.hackclub.app`

## Interactive API Reference

An interactive Scalar reference is served by the API:

- **Development**: `http://localhost:3000/docs` (OpenAPI at `/api/openapi.json`)
- **Production**: `https://hackai.crabby605.hackclub.app/docs` (OpenAPI at `/api/openapi.json`)

The OpenAPI document is hand-maintained (`crates/server/openapi.json`); endpoint paths and methods are cross-checked against the route modules. No codegen framework is used.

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

### User

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/me` | Session | Current user profile |
| POST | `/api/v1/me/profile` | Session | Update profile (username, profile_public, country_code) |
| GET | `/api/v1/me/username-availability/{username}` | Session | Check if username available |
| GET | `/api/v1/me/api-key` | Session | Check if API key exists (masked) |
| POST | `/api/v1/me/api-key` | Session | Rotate API key (returns new plaintext key once) |
| GET | `/api/v1/me/data-export.tar` | Session | Download a self-contained HTML report and JSON archive of the account data used for HackAI dashboards and reviews |

### Dashboard

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/dashboard/stats` | Session | Last-24h stats, mean PESDO when available; habit labels are null until synced |
| GET | `/api/v1/dashboard/insights` | Session | Insights (harness, language, active day, PESDO) |
| GET | `/api/v1/dashboard/snapshot` | Session | All-time tracked totals, hook-captured prompt count, writing/reading/waiting seconds, tokens, subagent calls, and feedback |
| GET | `/api/v1/dashboard/usage?from_ms=…&to_ms=…&timezone_offset_minutes=…` | Session | Date-range totals, daily human/agent activity, per-harness and per-project usage, languages, and latest/previous session comparison. Includes up to 1,000 chronological session points with project, harness, title, human/agent seconds, human-only credit, and Hacker Score for the dashboard trend. Today also includes hourly active-heartbeat minutes; omit both bounds for all time. Session titles are included; prompt and transcript content is not. |
| GET | `/api/v1/coach` | Session | Privacy-safe coaching patterns from opt-in derived evidence; never returns prompt text |
| GET | `/api/v1/risk-findings` | Session | Always-on integrity review signals; signals are not a fraud decision |
| GET | `/api/v1/rollups` | Session | Daily rollups for user |
| POST | `/api/v1/rollups/compute` | Session | Trigger rollup computation |

### Projects

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/projects?sort=time_desc` | Session | List projects; sort by time, last worked, or name in either direction |
| DELETE | `/api/v1/projects/{id}` | Session | Soft-delete project |
| PATCH | `/api/v1/projects/{id}` | Session | Update project name or Git URL |
| GET | `/api/v1/projects/{id}/detail` | Session | Project totals and last 60 daily rollups |
| GET | `/api/v1/projects/{id}/episodes` | Session | Last 100 episodes for project |
| GET | `/api/v1/projects/by-name/{name}/detail` | Session | Project totals by name |
| GET | `/api/v1/projects/by-name/{name}/episodes` | Session | Last 100 episodes for named project |
| POST | `/api/v1/projects/merge` | Session | Merge source into target project |

### Annotations

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| POST | `/api/v1/annotations` | Session | Create advisory annotation (body: `{session_key, label, evidence}`) |

### Episodes

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/episodes?limit=20&offset=0` | Session | Page through episodes; limit is 1–50 |
| GET | `/api/v1/episodes/{id}/improvement` | Session owner | Per-turn self-improvement narrative and Hacker Score delta, with advisory annotations and opted-in feedback attached to matching turns. Shows whether advisory annotations are applied or still awaiting verification; omits raw prompts, event IDs, source code, and tool output. |
| GET | `/api/v1/struggles` | Session | Struggle days with human/agent/struggle breakdown |

### Leaderboard

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/leaderboard` | Public | Top 100 opted-in users by recorded human activity (`human_seconds`) |

### Public Profiles

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/users/{username}` | Public | Public profile (username, display_name, avatar, country) |
| GET | `/api/v1/users/{username}/stats` | Public | Public profile statistics for the GitHub README card; private profiles return 404 |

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
| POST | `/api/v1/admin/users/{id}/ban` | Admin | Ban user (body: `{until?}`) |
| POST | `/api/v1/admin/users/{id}/unban` | Admin | Unban user |
| POST | `/api/v1/admin/users/{id}/shadow-ban` | Admin | Hide a user from public profile and leaderboard results |
| POST | `/api/v1/admin/users/{id}/unshadow` | Admin | Restore public visibility after shadow ban |
| POST | `/api/v1/admin/users/{id}/cooldown` | Admin | Set ingest cooldown (body: `{until}`) |

Sessions whose start time predates the project’s first successfully received HackAI sync are kept in the admin-only pre-initialization queue with zero credit. An admin approval restores the session’s stored candidate human-time credit; agent runtime remains excluded. Older projects use their earliest recorded batch as the initialization boundary.
| POST | `/api/v1/admin/hardware-ban` | Admin | Flag syncs presenting an observed SHA-256 hardware digest for review; uploads continue (body: `{sha256_hash}`) |
| DELETE | `/api/v1/admin/hardware-ban` | Admin | Remove the hardware review flag (body: `{sha256_hash}`) |
| POST | `/api/v1/admin/users/{id}/admin` | Admin | Grant/revoke admin role (body: `{is_admin}`) |
| GET | `/api/v1/admin/sessions` | Admin | Session integrity review (query: `limit`) |
| GET | `/api/v1/admin/harness-integrity` | Admin | Harness hook integrity review (query: `limit`) |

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
| POST | `/api/v1/cli/pairings/complete` | Session | Approve pairing (body: `{code}`), returns `{status, token}` |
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
| GET | `/api/v1/admin/users/{id}/risk-findings` | Admin | Integrity review signals and any recorded admin decision |
| POST | `/api/v1/admin/users/{id}/fraud-review` | Admin | Record `confirmed_fraud`, `not_fraud`, or `insufficient_evidence` with reviewer identity and timestamp |
| GET | `/api/v1/policy/skill` | Public | Server’s canonical annotation policy (SKILL.md) |

### SSE

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| GET | `/api/v1/sse` | Session | Server-Sent Events stream |

### Native Events (WakaTime compatible)

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| POST | `/v1/events` | Bearer token | Native event ingest |
| POST | `/api/hackatime/v1/users/current/heartbeats.bulk` | WakaTime Basic API key or HackAI Bearer token | WakaTime heartbeat bulk; Basic auth is base64 of the raw HackAI API key |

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
      "buckets": [{"evidence_ids": ["evt-1", "evt-2"]}]
    }
  ]
}
```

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

## Rate Limits

The API applies the following limits per 60-second window. Limits are per API process.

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
