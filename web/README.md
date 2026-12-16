# HackAI Web

The web app is a Next.js 16 App Router frontend for the Rust API in
`crates/server/`. It uses React 19 and Tailwind CSS v4. The API owns
authentication, persistence, scoring, and sync; the web app renders those API
responses.

## Run locally

Start PostgreSQL and the API first. From the repository root:

```bash
DATABASE_URL=postgres://hackai:hackai@localhost:5432/hackai \
FRONTEND_URL=http://localhost:3001 \
HACKAI_PUBLIC_URL=http://localhost:3001 \
cargo run -p hackai-server --bin hackai-server
```

Then start the web app:

```bash
cd web
bun install
INTERNAL_API_URL=http://127.0.0.1:3000 \
bun run next dev --webpack -p 3001 --hostname 127.0.0.1
```

Open `http://localhost:3001`. To sign in, also set the Hack Club Auth variables
and `SESSION_SIGNING_KEY` listed below for the API.

Two scripts cover other cases:

- `bun run dev:demo` shows the dashboard with local synthetic fixtures. Demo
  data is only enabled in development and only when there is no session cookie.
- `bun run dev` previews the web app against a deployed HTTPS API, using the API
  key in your `~/.hackai.cfg`. `INTERNAL_API_URL` must be on the same server as
  that file's `server_url`, so this script rejects a local HTTP API. It also
  serves the preview on your LAN and VPN addresses **without a login**: anyone
  who can reach port 3001 acts as your account. Use it only on networks you trust.

## Configuration

| Variable | Used by | Purpose |
|---|---|---|
| `INTERNAL_API_URL` | Web server | Rust API origin for server-rendered requests; defaults to `http://127.0.0.1:3000`. |
| `HACKAI_DEMO_MODE=1` | Web development server | Enables local synthetic dashboard fixtures when no session cookie is present. |
| `HC_AUTH_ISSUER` | Rust API | Hack Club Auth issuer. |
| `HC_AUTH_CLIENT_ID` | Rust API | OIDC client ID. |
| `HC_AUTH_CLIENT_SECRET` | Rust API | OIDC client secret. |
| `HC_AUTH_REDIRECT_URI` | Rust API | OIDC callback URI. |
| `FRONTEND_URL` | Rust API | Web origin used for auth redirects and CORS. |
| `HACKAI_PUBLIC_URL` | Rust API | Public web origin used in CLI device-pairing links. |
| `SESSION_SIGNING_KEY` | Rust API | Secret used to sign sessions; at least 32 random bytes. Sign-in is disabled without it. |
| `HACKAI_API_KEY_ENCRYPTION_KEY` | Rust API | Base64-encoded 32-byte key. Required to pair a CLI or create an API key. |

The Rust API also needs `DATABASE_URL`. Configure production secrets through
the deployment environment; do not put secrets in this app or commit them.

## Routes

- `/` — marketing page when signed out; dashboard for an authenticated user.
- `/dashboard` — authenticated workspace overview.
- `/downloads` — CLI install, login, API-key, and project setup instructions.
- `/projects` and `/projects/[id]` — project list and project details.
- `/struggles` and `/struggles/[id]` — session review.
- `/evidence` — the signed-in user's evidence bundles.
- `/profile/[username]` — public profile and shareable stats card when enabled.
- `/leaderboard` — public ranking by human activity.
- `/disputes` — project discussions between owners and reviewers.
- `/program-review` — opted-in projects for YSWS program reviewers.
- `/settings` — profile, API keys, devices, and Slack status.
- `/help` and `/compatibility` — user help and harness support.
- `/admin` — administrative views for authorized admins.
- `/status` — live API health status.

Other routes cover sign-in, onboarding, CLI pairing, and error states. `proxy.ts`
redirects signed-out visitors away from protected pages. The API reference is in [`docs/API.md`](../docs/API.md).

## Scripts

```bash
bun run dev       # Preview against a deployed HTTPS API; also opens LAN access
bun run dev:demo  # Loopback-only development server with synthetic fixtures
bun run typecheck
bun run lint
bun run test      # Unit tests
bun run test:ui   # Playwright smoke test
bun run build
```
