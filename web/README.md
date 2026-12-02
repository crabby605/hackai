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
INTERNAL_API_URL=http://127.0.0.1:3000 bun run dev
```

Open `http://localhost:3001`. To preview the dashboard with local synthetic
fixtures, use `bun run dev:demo`; demo data is only enabled in development and
only when there is no session cookie.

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
| `SESSION_SIGNING_KEY` | Rust API | Secret used to sign sessions. |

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
- `/admin` — administrative views for authorized admins.
- `/status` — live API health status.

Other routes cover sign-in, account settings, leaderboard, CLI pairing, and
error states. The API reference is in [`docs/API.md`](../docs/API.md).

## Scripts

```bash
bun run dev       # Next.js development server on port 3001
bun run dev:demo  # Loopback-only development server with synthetic fixtures
bun run typecheck
bun run lint
bun run build
```
