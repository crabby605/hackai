# Compatibility and feature coverage

HackAI works across multiple agent tools, but integration depth varies. “Native” means HackAI installs hooks or a plugin that observes live events. “Import” means the CLI reads a local history file. Imported history is not live capture, and a generic parser is not a verified native integration.

## Harnesses and environments

| Tool or environment | Current coverage | What to expect |
|---|---|---|
| Claude Code | Native hooks + local history import | Prompt and tool signals; local transcript collection. |
| Codex | Native hooks + local history import | Prompt and tool signals; rollout history is matched to the current project. |
| Cursor | Native hooks | Prompt, tool, subagent, and session events; no automatic history import. |
| GitHub Copilot CLI | Native project hooks | `hackai track` installs prompt, tool, and session lifecycle hooks; history still requires `hackai ingest copilot <file>`. |
| OpenCode | Native plugin + MCP + local database import | Session events and local history. |
| Amp | Workspace plugin plus MCP configuration | `hackai track` installs `.amp/plugins/hackai.ts` for live prompts, tool results, and turn boundaries, and adds the HackAI MCP server to `.amp/settings.json`. Reload Amp configuration after tracking. When you opt into previous-session parsing, HackAI lists and exports Amp threads through the signed-in Amp CLI and imports only those matching this repository. `hackai collect --backfill` repeats this on demand. Text is processed locally and only derived events are stored. |
| Gemini CLI | MCP + local history import | Local session history is collected; available live signals depend on MCP calls. |
| Antigravity | Native hooks | Prompt/tool lifecycle events; no automatic history import. |
| Cline | Native workspace hooks on macOS/Linux | `hackai track` installs prompt, tool, and task lifecycle hooks; enable Hooks in Cline settings if disabled. Cline's documented hook runner does not support Windows. |
| Roo Code | MCP tools for annotations and stats | MCP calls only; no session capture or history importer. |
| Zed | Transcript import only | `hackai ingest z-code <file>` for supported JSONL records; no native Zed hook or automatic history collector. |
| Windsurf | Native hooks | Prompt and code-edit events. |
| Browser-based chat | Not supported (out of scope) | HackAI does not capture browser pages or browser chat. |
| Other tools | Limited transcript adapters and local event interfaces | Aider wrapper/history import, Qwen Code and Kimi Code transcript import; formats must match the parser. |
| T3 Code | T3 environment MCP adapter + supported underlying agents | `hackai track` merges the HackAI MCP server into `~/.t3/userdata/settings.json`. T3 Code receives HackAI's MCP tools; prompt and tool lifecycle capture still depends on the underlying agent adapter. |
| Remote / SSH agents | Supported on the remote computer | Install HackAI on that computer, authenticate there with `hackai login` or its own `.hackai.cfg` API key, then use `hackai track` and `hackai sync` as usual. Its hooks collect remote activity and sync it to the same account. No local relay or port forward is needed. |
| ACP | Stdio agent proxy | Configure the ACP client to launch `hackai acp proxy --repo <project> -- <agent-command> [args...]`. HackAI relays ACP frames and records prompt features and lifecycle/tool markers locally; raw prompt blocks and tool payloads are not retained. ACP has no shared client configuration format, so this launch command must be set in the ACP client's own agent settings. No remote ACP transport. |

## Product capabilities

| Capability | Current coverage | Details |
|---|---|---|
| Backfill | Partial | `hackai track` can offer previous-session parsing; `hackai collect` and `hackai ingest` import supported local history. Coverage is harness-specific. |
| WakaTime compatibility | Partial | WakaTime plugins can post heartbeats with their standard `Basic base64(api_key)` header or HackAI Bearer auth. Automatic dual-forwarding to an existing WakaTime server/plugin is not configured by HackAI. |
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
```

The import commands derive normalized events locally. They do not upload transcript text. See the [CLI guide](CLI.md) for setup and collection details.
