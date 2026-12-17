# Compatibility and feature coverage

HackAI works across multiple agent tools, but integration depth varies. “Native” means HackAI installs hooks or a plugin that observes live events. “Import” means the CLI reads a local history file. Imported history is not live capture, and a generic parser is not a verified native integration.

## Harnesses and environments

| Tool or environment | Current coverage | What to expect |
|---|---|---|
| Claude Code | Native hooks + local history import | Prompt and tool signals; local transcript collection. |
| Codex | Native hooks + local history import | Prompt and tool signals; rollout history is matched to the current project. |
| Claude desktop app | Local history import | Code tab sessions in a tracked project, including its Git worktrees. Cowork sessions count when the tracked project is the first attached folder. Ordinary chats are not tracked. |
| Codex desktop app | Local history import | Sessions in a tracked project, including its Git worktrees. Sessions started without a project folder are not tracked. |
| Cursor | Native hooks + MCP + project rules | Prompt, tool, subagent, and session events; due checkpoint notices are surfaced by its hook, and annotation guidance plus HackAI MCP are installed. No automatic history import. |
| GitHub Copilot CLI | Native project hooks + MCP + instructions | `hackai track` installs prompt, transformed-prompt, tool, and session lifecycle hooks; due annotation checkpoints are added to transformed model context. History still requires `hackai ingest copilot <file>`. |
| OpenCode | Native plugin + MCP + local database import | Session events and local history. |
| Amp | Workspace plugin plus MCP configuration | `hackai track` installs `.amp/plugins/hackai.ts` for live prompts, tool results, turn boundaries, and supported checkpoint-context injection; it adds HackAI MCP to `.amp/settings.json`. Reload Amp configuration after tracking. Backfill is opt-in during `track` or can be repeated with `hackai collect --backfill`. Text is processed locally and only derived events are stored. |
| Gemini CLI | BeforeAgent hook + MCP + local history import | The hook injects due opt-in annotation checkpoints before a turn; MCP and local history import provide the other features. |
| Antigravity | Native hooks | Prompt/tool lifecycle events; no automatic history import. |
| Cline | Native workspace hooks on macOS/Linux + project rules | `hackai track` installs prompt, tool, and task lifecycle hooks plus annotation guidance; enable Hooks in Cline settings if disabled. Cline's documented hook runner does not support Windows. |
| Roo Code | MCP tools + project rules | HackAI MCP and annotation guidance are installed; the agent must call the tool. No session capture or history importer. |
| Zed | Transcript import only | `hackai ingest z-code <file>` for supported JSONL records; no native Zed hook or automatic history collector. |
| Windsurf | Native hooks + MCP + project rules | Prompt and code-edit events; due checkpoint notices are shown in hook output. HackAI MCP and annotation guidance are installed. |
| Other tools | Limited transcript adapters and local event interfaces | Aider wrapper/history import, Qwen Code and Kimi Code transcript import; formats must match the parser. |
| T3 Code | T3 environment MCP adapter + supported underlying agents | `hackai track` merges the HackAI MCP server into `~/.t3/userdata/settings.json`. T3 Code receives HackAI's MCP tools; prompt and tool lifecycle capture still depends on the underlying agent adapter. |
| Remote / SSH agents | Supported on the remote computer | Install HackAI on that computer, authenticate there with `hackai login` or its own `.hackai.cfg` API key, then use `hackai track` and `hackai sync` as usual. Its hooks collect remote activity and sync it to the same account. No local relay or port forward is needed. |
| ACP | Stdio agent proxy | Configure the ACP client to launch `hackai acp proxy --repo <project> -- <agent-command> [args...]`. HackAI relays ACP frames and records prompt features and lifecycle/tool markers locally; raw prompt blocks and tool payloads are not retained. ACP has no shared client configuration format, so this launch command must be set in the ACP client's own agent settings. No remote ACP transport. |

When annotation feedback is enabled, all live prompt adapters advance the same project-local checkpoint counter. Claude Code, Codex, Gemini CLI, OpenCode, Antigravity, Cline, Amp, and Copilot CLI can receive the reminder in model context. Cursor and Windsurf show due reminders through their hook output. The Aider wrapper and ACP proxy show due reminders in terminal output. HackAI installs annotation guidance and MCP configuration for MCP-capable harnesses; T3 Code and Roo Code still rely on the agent choosing to call the tool. Transcript-only imports such as Zed, Qwen Code, and Kimi Code cannot generate a live checkpoint.

## Product capabilities

| Capability | Current coverage | Details |
|---|---|---|
| Backfill | Partial | `hackai track` can offer previous-session parsing; `hackai collect` and `hackai ingest` import supported local history. Coverage is harness-specific. |
| Hackatime | Available | Time Hackatime recorded for the same project counts toward credited time, matched by Slack ID and by project or repository name. It includes past history. Overlap with HackAI sessions and AI coding time are left out. Hackatime's public stats setting must be on. |
| WakaTime compatibility | Partial | The heartbeat endpoint accepts WakaTime's `Basic base64(api_key)` header or HackAI Bearer auth. The official `wakatime-cli` cannot use it, because it only accepts UUID API keys. |
| You vs. agent | Available, estimated | Human activity is derived from prompts, edits, and commits; agent runtime is estimated from agent events. The estimates are split to avoid overlapping the two clocks. Only human activity can be credited. |
| YSWS review | Available for admins | Admin review and evidence APIs expose session details and time decisions. Review is not automatic validation by an external program. |
| Offline | Available | Derived snapshots queue locally and retry when the configured server is reachable and upload consent remains enabled. |
| Self-hosting | Available | The server and web app can be run with PostgreSQL; see [deployment](../BUILD.md) and [staging operations](STAGING.md). |
| Public profile | Available | Profiles and project stats cards can be public; project visibility follows the user's sharing settings. |
| Operating systems | Available | CLI builds and installation flows target Windows, macOS, and Linux. Harness hooks still depend on each harness being available on that OS. |
| Installation | Available | One-line shell install for macOS/Linux and PowerShell install for Windows; manual installation is documented in [INSTALL.md](../INSTALL.md). |
| Data sent to HackAI | Derived data only by default | Raw prompts, replies, code, paths, and tool output remain local. Sync can include derived activity, scores, token counts, annotations/feedback when opted in, and supported session titles. Review the exact fields in [What sync shares](../README.md#what-sync-shares). |

## Supported transcript commands

```sh
hackai ingest claude <file>
hackai ingest codex <file>
hackai ingest opencode <file-or-opencode.db>
hackai ingest gemini <file>
hackai ingest aider <file> --session-started-ms <unix-ms>
hackai ingest qwen-code <file>
hackai ingest kimi-code <file>
hackai ingest z-code <file>
hackai ingest copilot <file>
hackai ingest amp <thread.json>
```

The import commands derive normalized events locally. They do not upload transcript text. See the [CLI guide](CLI.md) for setup and collection details.
