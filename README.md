# HackAI

Local-first AI coding-time tracker. Extracts features—never prompts, code, paths, or tool output.

[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL_3.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)
[![Next.js](https://img.shields.io/badge/Next.js-16-black.svg)](https://nextjs.org)
[![PostgreSQL](https://img.shields.io/badge/PostgreSQL-16-blue.svg)](https://www.postgresql.org)

[![GitHub release](https://img.shields.io/github/v/release/crabby605/hackai?label=CLI%20release)](https://github.com/crabby605/hackai/releases/latest)
[![GitHub commits](https://img.shields.io/github/last-commit/crabby605/hackai/main?label=last%20commit)](https://github.com/crabby605/hackai/commits/main)
[![CLI downloads](https://img.shields.io/github/downloads/crabby605/hackai/total?label=CLI%20downloads)](https://github.com/crabby605/hackai/releases)

[![HackAI project coding stats](https://hackai.crabby605.hackclub.app/profile/crabby605/stats.png?project=20)](https://hackai.crabby605.hackclub.app/profile/crabby605/stats?project=20&utm_source=github&utm_medium=readme&utm_campaign=hackai_stats_card)

## Quick start

```bash
# Install CLI
curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash

# Track a project
cd your-project && hackai track --dashboard

# Pause collection for this project for an hour, or resume early
hackai pause --minutes 60
hackai resume

# Open local dashboard
hackai dash
```

Inside Codex, use `$hackai-pause 60` or `$hackai-resume`.
Inside Claude Code or OpenCode, use `/hackai-pause 60` or `/hackai-resume`.
The tracker installs these shortcuts when you run `hackai track`.

Use `hackai activity start writing`, `hackai activity start reading`, or
`hackai activity start waiting` to start a timer. Run `hackai activity stop`
to save it, then sync to see the breakdown in your dashboard. Timer totals
are attached to nearby recorded sessions and stay separate from credited time.

Run `cd web && bun run dev:demo` for the loopback dashboard with synthetic
data. Normal `bun run dev` uses the real authentication and API flow.

## Architecture

| Component | Tech | Port |
|-----------|------|------|
| **CLI** | Rust (Axum, SQLx, ratatui) | — |
| **API Server** | Rust + PostgreSQL | 3000 |
| **Web Dashboard** | Next.js 16 + Tailwind v4 | 3001 |

## Documentation

- [Local build & development](BUILD.md)
- [API reference](docs/API.md)
- [CLI commands and harness support](docs/CLI.md)

## Privacy

- Raw prompts, code, file paths, and tool output **never leave your machine**
- Only derived features (classification labels, timing, Hacker Score) sync when dashboard uploads are enabled; pass `--local-only` to disable them
- AGPLv3 — self-host freely, contribute back

## License

AGPL-3.0 — see [LICENSE](LICENSE).
