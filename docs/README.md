# Documentation

See [root README.md](../README.md) for project overview.

| Guide | Contents |
|---|---|
| [Install](../INSTALL.md) | Installing the CLI and connecting a project |
| [CLI](CLI.md) | Commands, harness setup, time calculation, sync, and signing |
| [Compatibility](COMPATIBILITY.md) | What works with each harness and operating system |
| [API](API.md) | Endpoints, sync payload, reviews, and rate limits |
| [Build](../BUILD.md) | Local development, migrations, and tests |
| [Staging](STAGING.md) | Deploying to and using staging |
| [Packaging](PACKAGING.md) | Package managers and the release checklist |
| [Release signatures](RELEASE_SIGNATURES.md) | Verifying a CLI release |
| [Change log](CHANGELOG.md) | Changes in each release |

## Architecture

- **Rust API** (`crates/server/`) - Axum + PostgreSQL on port 3000
- **Next.js Web** (`web/`) - Next.js 16, React 19 + Tailwind v4 on port 3001
- **Database** - PostgreSQL with migrations in `crates/server/migrations/`

## Deployment

- Rust binaries: `cargo build --release -p hackai-server` (builds `hackai-server` and `hackai-migrate`)
- Web: `cd web && npm run build`
- Caddy proxies to the API (3000) and web (3001). With Docker Compose it also handles HTTPS; on the systemd host, the Hack Club domain edge does.

### Docker Compose

Docker Compose runs PostgreSQL, a one-shot migration job, the API, the web
server, and Caddy. Caddy obtains TLS certificates for `DOMAIN` automatically.

```sh
cp .env.example .env
# Edit .env: set DOMAIN, POSTGRES_PASSWORD, SESSION_SIGNING_KEY,
# HACKAI_API_KEY_ENCRYPTION_KEY, and Hack Club OIDC credentials.
docker compose up -d --build
docker compose ps
docker compose logs -f migrate api web caddy
```

The `migrate` service must complete successfully before the API starts. For a
subsequent release, pull or copy the new source and run `docker compose up -d
--build`; the migration job is safe to re-run. PostgreSQL data is kept in the
named `postgres-data` volume. Back it up before a major upgrade:

```sh
docker compose exec -T db sh -c 'pg_dump -U "$POSTGRES_USER" "$POSTGRES_DB"' > hackai.sql
```

On the systemd host, `deploy/backup.sh` saves the database, programs and web
bundle before each deploy and keeps the last five. To return to one:

```bash
ssh <host> bash -s -- <backup name> < deploy/rollback.sh
```

This undoes newer migrations and keeps data synced since the deploy. Add
`--restore-data` after the name to also restore the data from the backup; anything written
after it is then lost from the live database. The rollback first saves the
current database next to the backups.

## Auth

Hack Club OIDC via `HC_AUTH_CLIENT_ID`/`HC_AUTH_CLIENT_SECRET`. The API also needs `SESSION_SIGNING_KEY`; without all three it starts with sign-in disabled. Sessions use the `__Host-hackai_session` cookie over HTTPS and `hackai_session` over local HTTP.
