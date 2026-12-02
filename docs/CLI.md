# CLI commands and harness support

`hackai` collects locally derived session activity and can sync it to the
HackAI server. Run commands from the project directory unless a `--repo` or
positional project path is shown.

## Start tracking

```sh
hackai track                 # installs adapters and enables background sync
hackai track --local-only    # collect locally; do not upload
hackai track --dashboard     # enable upload and background sync
hackai login                 # connect through browser pairing
HACKAI_API_KEY=... hackai login  # store an API key from the environment
hackai sync                  # collect and upload
hackai status                # show tracking, consent, and queue status
hackai dash                  # open the terminal dashboard
```

Tracking installs project-local adapters. Interactive first-time tracking asks
before enabling dashboard upload; noninteractive tracking enables it by
default. Use `--local-only` to keep data on the device. Run `hackai login` to
authorize the background worker. To stop collection temporarily, use
`hackai pause --minutes 30` (1–1440 minutes) and
`hackai resume`. To stop tracking, use `hackai untrack`; `--local-only` skips
the dashboard deletion prompt. `hackai purge` and `hackai uninstall` are local
state removal aliases.

## Harness coverage

Coverage differs by harness. Native hooks and wrappers capture live signals;
transcript import can add history where supported.

| Harness | Live integration | Local history import |
|---|---|---|
| Claude Code | Project hooks | `hackai collect` or `hackai ingest claude <file>` |
| Codex | Project hooks | `hackai collect` or `hackai ingest codex <file>` |
| OpenCode | Project plugin hooks and MCP config | `hackai collect` or `hackai ingest opencode <file-or-opencode.db>` |
| Gemini CLI | MCP config | `hackai collect` or `hackai ingest gemini <file>` |
| Aider | `hackai harness aider -- <aider arguments>` wrapper | `hackai ingest aider <file> --session-started-ms <unix-ms>` |
| Antigravity | Project hooks | No automatic history collector is advertised |
| Cursor | Prompt, tool, subagent, and session hooks | No history importer is advertised |
| Windsurf | Prompt and code-edit hooks | No history importer is advertised |
| Qwen Code, Kimi Code, Zed, Copilot | No native hook adapter is advertised | `hackai ingest <harness> <file>` for supported transcript formats |

The `hackai ingest` and `hackai watch` commands take a harness value from
`claude`, `codex`, `opencode`, `gemini`, `aider`, `qwen-code`, `kimi-code`,
`z-code`, or `copilot`. `hackai collect` discovers supported local history
stores and imports data it can associate with the current project.

To install adapters explicitly, use `hackai harness install`. `hackai install`
installs MCP configuration, supported harness adapters, and the server
annotation policy. Add `--global` to target your user profile. Running
`hackai track` installs project-local adapters without requiring a network
connection; it fetches the policy when available.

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

## Other commands

- `hackai export --preview` — inspect a redacted evidence bundle locally.
- `hackai export --preview --upload` — upload the approved redacted bundle.
- `hackai mcp` — run the stdio MCP server.
- `hackai api --path /api/v1/...` — call an authenticated API endpoint; add
  `--method POST` and `--body '{"key":"value"}'` when the endpoint needs a body.
- `hackai update` — check for and install the latest release binary.
- `hackai queue list|process|clear` — inspect, retry, or discard offline syncs.
- `hackai --help` and `hackai <command> --help` — authoritative option help.
