# HackAI

HackAI tracks how you work with AI coding agents. Review your sessions, see human activity and estimated agent runtime, and share your progress when you choose.

[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL_3.0-blue.svg)](LICENSE)
[![Next.js](https://img.shields.io/badge/Next.js-16-black.svg)](https://nextjs.org)
[![PostgreSQL](https://img.shields.io/badge/PostgreSQL-16-blue.svg)](https://www.postgresql.org)

[![GitHub release](https://img.shields.io/github/v/release/crabby605/hackai?label=CLI%20release)](https://github.com/crabby605/hackai/releases/latest)
[![GitHub commits](https://img.shields.io/github/last-commit/crabby605/hackai/main?label=last%20commit)](https://github.com/crabby605/hackai/commits/main)
[![CLI downloads](https://img.shields.io/github/downloads/crabby605/hackai/total?label=CLI%20downloads)](https://github.com/crabby605/hackai/releases)

[![HackAI project coding stats](https://hackai.crabby605.hackclub.app/profile/crabby605/stats.png?project=20)](https://hackai.crabby605.hackclub.app/profile/crabby605/stats?project=20&utm_source=github&utm_medium=readme&utm_campaign=hackai_stats_card)

[Download HackAI](https://hackai.crabby605.hackclub.app/downloads) · [Open the dashboard](https://hackai.crabby605.hackclub.app/dashboard) · [Check service status](https://hackai.crabby605.hackclub.app/status)

## Install and track a project

See the [installation guide](INSTALL.md) for step-by-step setup and instructions for coding agents.

**macOS or Linux**

```bash
curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash
```

Follow any PATH instructions the installer prints.

**Windows x64 (PowerShell)**

```powershell
irm https://github.com/crabby605/hackai/releases/latest/download/install.ps1 | iex
```

**From any project folder**

```bash
cd your-project
hackai track
```

Git is optional. In a Git project, HackAI groups activity at the repository root; in a standalone folder, it tracks that folder directly. Run `hackai track` in each project folder you want to include.

During interactive tracking, choose whether to sync to the dashboard, receive collaboration feedback, and import available session history. If you choose dashboard sync without an existing API key, `hackai track` shows a sign-in link and waits for Enter before opening it. The first sync runs after authorization. You can also use the [Downloads page](https://hackai.crabby605.hackclub.app/downloads) to create an API key and download `.hackai.cfg` into the project root. Use `hackai track --local-only` to keep tracking on your device.

## Review and manage activity

- Open `hackai dash` for the terminal dashboard, or use the web dashboard to review synced projects, session timelines, token usage where available, and Hacker Score.
- Use `hackai status` to check tracking and sync status. Run `hackai sync` to upload immediately when dashboard sync is enabled.
- Run `hackai update` to install the latest release, or `hackai update --check` to only look for one. Run `hackai track` again afterwards to refresh the installed hooks.
- Pause collection with `hackai pause --minutes 60` and restart with `hackai resume`. The installed shortcuts are `$hackai-pause` in Codex and `/hackai-pause` in Claude Code and OpenCode.
- To record writing, reading, or waiting, use `hackai activity start writing` (or `reading` or `waiting`) followed by `hackai activity stop`. The dashboard shows these timers separately from credited time.

Live hooks, MCP configuration, and transcript import vary by harness. See the [CLI and harness guide](docs/CLI.md) for setup and the [compatibility matrix](docs/COMPATIBILITY.md) for native integrations, import-only tools, operating systems, privacy, and unsupported workflows. Current adapters include Claude Code, Codex, Copilot CLI, Cline (macOS/Linux), Cursor, Windsurf, Antigravity, OpenCode, and Gemini CLI; Aider, Roo Code, and Amp use the wrapper, import, or MCP paths described there.

## How time is calculated

HackAI uses timestamps from prompts, human edits, commits, and agent events to estimate activity. It caps gaps and merges overlapping intervals within a project episode. Only human activity can increase credited time; estimated agent runtime is shown separately. The [time calculation guide](docs/CLI.md#how-hackai-calculates-time) gives the exact rules and an example.

## Share your stats

Use **Copy GitHub Markdown** on the dashboard to embed your stats card in a README. The account card adds credited time and session counts from projects included in public stats. A project card uses a `project` query parameter with its HackAI project ID, as shown in the card above.

Public profiles include projects by default. In **Projects → Edit project → Public stats card**, choose whether a project follows your profile or is always included or excluded. **Always include** makes those project totals public even when the profile is private. The leaderboard ranks opted-in public accounts by human activity time.

## What sync shares

Raw prompts, replies, code, source file paths, and tool output stay on your device. With dashboard sync enabled, HackAI sends derived activity and scoring data, including the time and type of each event used to calculate your hours. The server looks up your Slack ID and tracked project names on Hackatime to count your editor time. Feedback and supported session titles can sync when you enable collaboration feedback. Public cards show aggregate credited time and session counts.

## Development

| Component | Stack | Local port |
|---|---|---|
| CLI | Rust and Ratatui | — |
| API | Axum, SQLx, PostgreSQL | 3000 |
| Web | Next.js and Tailwind | 3001 |

Start with the [local build guide](BUILD.md), [API reference](docs/API.md), and [documentation index](docs/README.md). Changes in each release are in the [change log](docs/CHANGELOG.md). For a web preview with synthetic data, run `cd web && bun run dev:demo`.

## License

[AGPL-3.0-or-later](LICENSE).
