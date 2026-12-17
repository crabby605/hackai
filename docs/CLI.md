# CLI commands and harness support

`hackai` collects locally derived session activity and can sync it to the
HackAI server. Run commands from the project directory unless a `--repo` or
positional project path is shown.

## Start tracking

```sh
hackai track                 # track this folder, install adapters, sign in if needed, and sync
hackai track --local-only    # collect locally; do not upload
hackai track --dashboard     # enable upload and background sync
hackai track --feedback      # explicitly enable feedback without a prompt
hackai track --import-history # include earlier sessions without a prompt
hackai login                 # connect through browser pairing (also started by hackai track)
HACKAI_API_KEY=... hackai login  # store an API key from the environment
hackai sync                  # collect and upload
hackai status                # show tracking, consent, and queue status
hackai dash                  # open the terminal dashboard
```

Tracking installs project-local adapters. Interactive first-time tracking asks
before enabling dashboard upload and constructive collaboration feedback.
Noninteractive tracking remains local-only and keeps feedback off unless
`--dashboard` and `--feedback` are explicitly supplied. If interactive tracking
enables dashboard upload without existing credentials, HackAI shows a pairing
URL and waits for Enter before opening it.
Use `hackai login --device` for manual pairing. The first sync runs after authorization. Use `--local-only` to keep data on the device. The single
per-user background worker syncs every opted-in project on this device. To stop collection temporarily, use
`hackai pause --minutes 30` (1–1440 minutes) and
`hackai resume`. To stop tracking, use `hackai untrack`; `--local-only` skips
the dashboard deletion prompt. `--dashboard` deletes the project named after the GitHub
repository, or after the folder when there is no GitHub remote; if that fails, local data is kept. `hackai purge` and `hackai uninstall` are local
state removal aliases.

## How HackAI calculates time

HackAI estimates activity from timestamps in the local event timeline. It does not sample terminal keystrokes, clicks, scrolling, or paste activity. Optional tmux focus signals do not change these time estimates.

| Metric | Calculation |
|---|---|
| Human activity | Link successive human prompts, human edits, or Git commits. Count up to two minutes per gap. Where this overlaps an agent interval, the recorded split assigns the overlap to the agent. |
| Estimated agent runtime | Match each prompt to the last agent event before the next prompt in the same harness session. Count up to five minutes per prompt with a recorded agent event. |
| Recorded time | Take the union of human and agent intervals within the project episode, so overlapping intervals count once there. |
| Credited time | Count only the derived human activity intervals. Estimated agent runtime is reported separately and never added to credited time. |
| Writing, reading, and waiting | Sum completed activity timers separately. A prompt submission alone does not show when writing began or distinguish reading from waiting. |

The CLI shows these results locally. On sync it also sends the timeline's event times and types, without content, and the server calculates the hours itself using the same rule. Imported history is calculated the same way and still waits for admin review.

### Hackatime

The server also counts time Hackatime recorded for the same project, matched by Slack ID and project or repository name. It checks after a sync, at most once an hour, and needs Hackatime's public stats setting on. To avoid counting anything twice, it leaves out:

- every moment between the start and end of any HackAI session, in any project;
- every moment already counted for another Hackatime project;
- time Hackatime marks as AI coding.

This is recalculated on every sync, so importing a session later takes its overlapping Hackatime time back out. Time from before tracking started waits for admin review. Hackatime time is not covered by the signed receipt.

### Parallel sessions

The server credits each moment once, across all projects. When two sessions overlap, the one that started first keeps the shared time. Time waiting for review or rejected never takes time from a session that counts. The CLI's local totals do not do this, so they can be higher than the dashboard's. Agent runtime is not changed. Sessions from CLIs that send no timeline cannot be compared and keep their totals.

The activity timeline can include simultaneous harness sessions. Matching uses each event's harness and session, while overlapping time is merged within the project episode. Paused activity is excluded. The leaderboard ranks by recorded human activity, and Hacker Score is a separate metric.

<details>
<summary>Example</summary>

You send a prompt at 10:00, an agent event is recorded at 10:01, and you send another prompt in the same session at 10:02. The derived human interval is two minutes and overlaps the estimated agent interval. The overlap is counted once in recorded activity, and only the two human minutes are credited.

</details>

## Terminal focus with tmux

From the tmux pane you want to track, run:

```sh
tmux set-option -s focus-events on
hackai harness focus
```

Use a terminal that supports focus reporting and make sure `hackai` is on the tmux server's PATH. Focus changes are recorded for tracked projects unless collection is paused. Each event records direction, time, and a hashed pane identifier. These events sync with other harness events when dashboard sync is enabled. Run `hackai harness focus --disable` in that pane to remove the hooks.

## Harness coverage

Coverage differs by harness. Native hooks and wrappers capture live signals;
transcript import can add history where supported.

| Harness | Live integration | Local history import |
|---|---|---|
| Claude Code | Project hooks | `hackai collect` or `hackai ingest claude <file>` |
| Codex | Project hooks | `hackai collect` or `hackai ingest codex <file>` |
| OpenCode | Project plugin hooks and MCP config | `hackai collect` or `hackai ingest opencode <file-or-opencode.db>` |
| Gemini CLI | `hackai track` installs a `BeforeAgent` checkpoint hook and MCP config | `hackai collect` or `hackai ingest gemini <file>` |
| Aider | `hackai harness aider -- <aider arguments>` wrapper | `hackai ingest aider <file> --session-started-ms <unix-ms>` |
| Antigravity | Project hooks | No automatic history collector is advertised |
| Cursor | Prompt, tool, subagent, and session hooks | No history importer is advertised |
| Windsurf | Prompt and code-edit hooks | No history importer is advertised |
| GitHub Copilot CLI | `hackai track` installs project hooks | `hackai ingest copilot <file>`; no automatic history collector |
| Cline | `hackai track` installs workspace hooks on macOS/Linux; enable Hooks in Cline settings if disabled | No automatic history collector |
| Roo Code | MCP tools for annotations and stats | No live session capture or history importer |
| Amp | `hackai track` installs a workspace plugin and adds the HackAI MCP server; reload Amp configuration | Live prompt, tool-result, and turn lifecycle signals. Answer yes to the previous-session prompt to backfill matching threads from your signed-in Amp CLI. Later, run `hackai collect --backfill`. For a single manual export, use `amp threads export T-… > thread.json` then `hackai ingest amp thread.json`. Parsing stays local and raw transcript text is not stored. |
| T3 Code | `hackai track` adds HackAI MCP to `~/.t3/userdata/settings.json` | Supported underlying harnesses provide lifecycle capture; T3 itself does not expose session hooks to this adapter |
| ACP-compatible clients | Stdio proxy: `hackai acp proxy --repo <project> -- <agent-command> [args...]` | Live prompt features and lifecycle/tool markers; no raw prompt or tool text retained |
| Qwen Code, Kimi Code, Zed | No native hook adapter | `hackai ingest <harness> <file>` for supported transcript formats |

The `hackai ingest` and `hackai watch` commands take a harness value from
`claude`, `codex`, `opencode`, `gemini`, `aider`, `qwen-code`, `kimi-code`,
`z-code`, `copilot`, or `amp`. `hackai collect` discovers supported local history
stores and imports data it can associate with the current project.

Run `hackai track` again after updating HackAI to refresh supported harness
hooks, local MCP configuration, and annotation guidance. Harnesses that cannot
inject model context show checkpoint notices through their available hook or
terminal output; transcript-only importers have no live checkpoint signal.

## CLI updates

Official release builds can update themselves with `hackai update`. Before
replacing the executable, the updater checks the release's detached ML-DSA-65
signature, repository and version, then compares the downloaded binary's size
and SHA-256 digest with the signed manifest. Downloads are size-capped and
staged beside the executable before an atomic replacement. Source builds do
not contain the release verification key and cannot self-update.

Terminal commands check for a new release once a day and ask before installing.
The background worker also checks daily and shows one desktop notice per release
on macOS and Linux; it never installs by itself. It restarts itself after an
update. Set `HACKAI_NO_UPDATE_CHECK=1` to turn the checks off.

Installers validate release tags and cap downloaded assets before extracting
them. They use HTTPS and the release checksum sidecars for the initial install;
the detached ML-DSA signature is checked by later self-updates. The first
install therefore still relies on the HTTPS delivery path and its checksum
sidecar rather than independently verifying the release signature.

For an ACP-compatible editor, set its agent command to the absolute path of
`hackai` and pass `acp proxy --repo <project> -- <agent-command> [args...]` as
arguments. The proxy relays the ACP stdio stream unchanged. When the project is
tracked and not paused, it stores prompt-derived features and event markers;
prompt text, agent replies, tool arguments, and tool output are not retained.
Configure the editor's own consent and command-approval controls as usual.
ACP has no shared client configuration file, so HackAI cannot safely edit every
ACP client's provider settings. For T3 Code, add the proxy command under
Settings → Providers → Add provider → Show more → Local ACP command; project
tracking still automatically installs T3's separate MCP adapter.

To install adapters explicitly, use `hackai harness install`. `hackai install`
installs MCP configuration, supported harness adapters, and the server
annotation policy. Add `--global` to target your user profile. Running
`hackai track` works in any project folder. Git is optional: Git folders are
grouped at their repository root, while standalone folders are tracked directly.
Run it once in each project folder you want to track. It installs adapters for
that folder without requiring a network connection and fetches the policy when
available.

## Session review and sync

```sh
hackai activity start writing
hackai activity start reading
hackai activity start waiting
hackai activity status
hackai activity stop

hackai collect
hackai process
hackai transcript
hackai sync
hackai queue list
hackai queue compact [--dry-run]
hackai queue process
hackai queue clear
```

Only one manual activity timer can run at a time. Stop it to record the
interval; HackAI associates the interval with a nearby session. These timers
are manual estimates, not automatic keystroke or reading-time measurement.

Sync uploads derived classifications, timing, and other bounded signals. Raw
prompt text, code, paths, and tool output are not part of the sync payload.
Offline snapshots are retried only for their project and bound server/account,
while that project's dashboard upload consent is enabled. Snapshots created
before login are bound on the first authenticated sync from the same project.

API credentials are read from the user's home `~/.hackai.cfg`, so one account
login works across every tracked project on that computer. A project-local
`.hackai.cfg` remains a fallback for a different server when no matching home
credential is configured. `HACKAI_API_KEY` explicitly overrides saved keys for
the selected server. On Unix, HackAI restricts a config file to owner-only
permissions when it reads it. HackAI does not use the system keychain for API
credentials. Pairing another computer or creating a key in Settings never
revokes existing credentials; Settings lists active devices for review. `hackai
logout` removes the local credential only. HackAI does not revoke keys remotely.
Queues created by older versions with a system-keychain signature are preserved
but cannot be opened automatically; the CLI reports this without prompting for
keychain access. Use `hackai queue clear` only if you choose to discard that
legacy queue, then run `hackai sync` to create a new local queue if needed.
If a signed queue exceeds the safe 128 MiB read limit, HackAI leaves it
untouched and stores new failed snapshots as separate signed files (bounded to
256 MiB total). `hackai queue list` and `hackai queue process` can inspect and
retry those new files without loading the large legacy queue into memory.
`hackai queue compact --dry-run` reports how repeated snapshots for the same
project and account would merge; without `--dry-run` it rewrites the signed
queue with the newest snapshot per project/account, keeping the largest token
counters and unioning cursor-based logs. Run it after a long offline period or
after an oversized legacy queue, and keep a backup of `~/.hackai/sync_queue.json`
before destructive operations.

### Signed uploads and server receipts

Browser pairing on a compatible server enrolls an ML-DSA-65 upload key with the
issued API token. The CLI stores the private key in the local user data directory
without using the system keychain. The HackAI server stores the public key
alongside the account token record. Pair again to enroll an existing install.
The CLI re-enrolls its existing public key on sync, which repairs a missing
server-side signing-key registration without rotating or replacing the API key.
On Unix, the key directory is restricted to the current account and the key
file is created with owner-only permissions. The key is ML-DSA-65 in PKCS#8
form. Existing Ed25519 enrollments must be paired again after the server
migration. This avoids keychain prompts, but does not isolate the key from
another process running as that same account.

A paired credential requires a valid signature on `/api/v2/upload`,
`/api/v2/upload/bulk`, and `/api/v1/evidence-bundles`, including queued
retries. A bulk request signs the exact bulk request body and the
`/api/v2/upload/bulk` path; deprecated v1 upload routes sign their exact
request path and body. The server requires signed uploads by
default; setting `HACKAI_REQUIRE_SIGNED_UPLOADS=0` temporarily permits legacy
unsigned credentials during a migration. Required-signature mode also requires
the server receipt signer to be available. If a batch is stored but its receipt
cannot be signed, the server returns a sync acknowledgement with a pending
receipt status. The CLI retains and retries the identical batch ID, avoiding
duplicate credit. API keys rotated in the web UI do not have a client signing
key; run `hackai login` to enroll a new one.

Configure `HACKAI_RECEIPT_KMS_URL`, `HACKAI_RECEIPT_KMS_KEY_ID`, and the private
server environment variable `HACKAI_RECEIPT_KMS_TOKEN` to sign acceptance
receipts with a dedicated CF-SoftKMS ML-DSA-65 key. Set the URL to the Worker
origin; the server derives `/v1/keys/{id}/sign` from it. The token is a
server-only secret and must not be shipped to clients. The receipt contains the
exact signed message, key ID, and key version; fetch and retain the matching
public key from CF-SoftKMS to verify it offline. The CLI saves receipts beneath
`hackai/upload-receipts` in the OS user data directory. The client signature
proves possession of the paired local key; the KMS signature proves that HackAI
accepted the exact payload and, for sessions with a timeline, the hours the
server calculated. Neither signature certifies that the activity happened or
that time was approved.

## Other commands

- `hackai export --preview` — inspect a redacted evidence bundle locally.
- `hackai export --preview --upload` — upload the approved redacted bundle.
- `hackai mcp` — run the stdio MCP server.
- `hackai acp proxy --repo <project> -- <agent-command> [args...]` — proxy a local ACP stdio agent.
- `hackai api --path /api/v1/...` — call an authenticated API endpoint; add
  `--method POST` and `--body '{"key":"value"}'` when the endpoint needs a body.
- `hackai update` — check for and install the latest release binary; `--check`
  only reports whether one exists.
- `hackai queue list|compact|process|clear` — inspect, merge, retry, or discard offline syncs.
- `hackai whoami` — show the signed-in account.
- `hackai merge` — choose two dashboard projects and merge one into the other. This cannot be undone.
- `hackai watch <harness> <file>` — keep importing one transcript as it grows.
- `hackai observe` — collect Git activity once, or repeatedly with `--interval-seconds`.
- `hackai audit` — show where the local audit log is.
- `hackai config checkpoint-turn-interval <5-100>` — set how many prompts pass between feedback checkpoints.
- `hackai --help` and `hackai <command> --help` — authoritative option help.
