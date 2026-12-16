# Local Build & Development

## Prerequisites

- **Rust** current stable, 1.88 or newer (`rustup default stable`), plus CMake; Windows and x86 builds may also need NASM
- **Node.js** 24 (the version CI uses) with **bun** (`curl -fsSL https://bun.sh/install | bash`)
- **PostgreSQL** 16+ (local or Docker)
- **cargo-fuzz** for parser fuzzing: `cargo install cargo-fuzz`

## One-time setup

```bash
# Clone
git clone https://github.com/crabby605/hackai
cd hackai

# Database (Docker)
docker run --name hackai-db -d \
  -e POSTGRES_USER=hackai \
  -e POSTGRES_PASSWORD=hackai \
  -e POSTGRES_DB=hackai \
  -p 5432:5432 postgres:16

# Or use a local Postgres instance and set DATABASE_URL
```

## Environment

The Rust server reads these values from its process environment; it does not
automatically load the repository `.env` file. Export them in the API terminal
or source the file there:

```env
DATABASE_URL=postgres://hackai:hackai@localhost:5432/hackai
FRONTEND_URL=http://localhost:3001
HACKAI_PUBLIC_URL=http://localhost:3001
```

That is enough to run the API. Some features need more:

| Variable | Needed for |
|---|---|
| `HC_AUTH_CLIENT_ID`, `HC_AUTH_CLIENT_SECRET`, `SESSION_SIGNING_KEY` | Signing in |
| `HACKAI_API_KEY_ENCRYPTION_KEY` | Pairing a CLI and creating API keys (`openssl rand -base64 32`) |
| `HACKAI_REQUIRE_SIGNED_UPLOADS=0` | Accepting syncs locally without a receipt signer |
| `HACKAI_BIND_ADDRESS` | Listening somewhere other than `0.0.0.0:3000` |

## Run everything

```bash
# Terminal 1: API server (port 3000)
DATABASE_URL=postgres://hackai:hackai@localhost:5432/hackai \
FRONTEND_URL=http://localhost:3001 \
HACKAI_PUBLIC_URL=http://localhost:3001 \
cargo run -p hackai-server --bin hackai-server

# Terminal 2: Web dashboard (port 3001)
cd web && bun install
INTERNAL_API_URL=http://127.0.0.1:3000 \
bun run next dev --webpack -p 3001 --hostname 127.0.0.1
```

`bun run dev` is for something else: it previews the web app against a deployed
HTTPS API with your own API key. See the [web README](web/README.md#run-locally).

## Database migrations

```bash
# Apply migrations. The API server also does this when it starts.
DATABASE_URL=postgres://hackai:hackai@localhost:5432/hackai \
cargo run -p hackai-server --bin hackai-migrate

# Undo every migration newer than 66
DATABASE_URL=postgres://hackai:hackai@localhost:5432/hackai \
cargo run -p hackai-server --bin hackai-migrate -- --undo-to 66
```

To add one, create `crates/server/migrations/NNNN_name.sql` with the next number,
and `NNNN_name.down.sql` that undoes it. CI fails without the undo file. Never
edit a migration that has been applied. Migrations up to 66 have no undo file.

## Testing

```bash
# All Rust tests + clippy + fmt
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check

# Parser fuzzing (requires nightly)
cd fuzz && cargo +nightly fuzz run claude_jsonl_parser

# Web checks
cd web && bun run lint && bun run typecheck && bun run test && bun run build

# Load and abuse scenarios (11)
python scripts/load_test.py

# XSS test corpus (33 payloads)
python web/tests/xss_test.py
```

## CLI binary

```bash
# Build release
cargo build --release -p hackai

# Binary at ./target/release/hackai
./target/release/hackai --help
```

## Project structure

```
crates/
  cli/          # CLI binary (hackai)
  server/       # Axum API server (hackai-server)
  parser/       # Transcript parsers (Claude, Codex, Gemini, OpenCode, Aider, etc.)
  scorer/       # PESDO scoring formula
  schema/       # Shared types
  gitx/         # Git utilities

web/
  app/          # Next.js App Router pages
  components/   # React components (charts, UI)
  lib/          # Shared utilities
```

## Common tasks

| Task | Command |
|------|---------|
| Add endpoint | Edit `crates/server/src/main.rs` or modules, register in router, update `docs/API.md` |
| Add DB column | Add `NNNN_name.sql` and `NNNN_name.down.sql` → run `hackai-migrate` → update Rust structs and queries |
| New parser | Add to `crates/parser/src/lib.rs`, add tests, update `crates/cli/src/commands/ingest.rs` |
| Update CLI deps | Edit `crates/cli/Cargo.toml`, run `cargo build` |

## Troubleshooting

- **`trailing junk after numeric literal` during migrations**: the database is older than PostgreSQL 16
- **Migration changes not picked up**: run `touch crates/server/src/main.rs crates/server/src/bin/hackai-migrate.rs` and rebuild
- **Port conflicts**: set `HACKAI_BIND_ADDRESS` for the API and `-p` for the web server
- **Web build fails**: `cd web && rm -rf .next node_modules && bun install`
- **DB connection**: Verify `DATABASE_URL` and that Postgres accepts local connections

## Production deploy

See `scripts/deploy.sh` and `deploy/` for systemd + Caddy setup on a VPS, and the
[deployment notes](docs/README.md#deployment) for Docker Compose, backups, and rollback.

The CLI release workflow attaches `trusted-cli-releases.sql` with the SHA-256
hashes of the standalone release binaries. After reviewing a CLI release, an
operator can register those exact builds with
`psql "$DATABASE_URL" -f trusted-cli-releases.sql`; unknown builds remain
usable but are marked for integrity review until registered.
