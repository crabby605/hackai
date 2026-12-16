#!/usr/bin/env bash
# Runs on the host as root, before a deploy. Saves the database, server
# programs and web bundle so deploy/rollback.sh can return to them.
# Usage: backup.sh <name>
set -euo pipefail
umask 077

NAME="${1:?usage: backup.sh <name>}"
SERVER_ROOT="${HACKAI_SERVER_ROOT:-/root/hackai}"
WEB_ROOT="${HACKAI_WEB_ROOT:-/opt/hackai-web}"
ENV_FILE="${HACKAI_SERVER_ENV:-$SERVER_ROOT/config/server.env}"
KEEP=5

set -a
# shellcheck disable=SC1090
. "$ENV_FILE"
set +a

BACKUPS="$SERVER_ROOT/backups"
mkdir -p "$BACKUPS"
PARTIAL="$BACKUPS/.partial-$NAME"
trap 'rm -rf "$PARTIAL"' EXIT
mkdir "$PARTIAL"

psql "$DATABASE_URL" -Atc 'SELECT max(version) FROM _sqlx_migrations' > "$PARTIAL/schema-version"
grep -qE '^[0-9]+$' "$PARTIAL/schema-version"
# The app's user does not own every object, so dump as the admin user.
DATABASE="$(psql "$DATABASE_URL" -Atc 'SELECT current_database()')"
(cd / && runuser -u postgres -- pg_dump --format=custom "$DATABASE") > "$PARTIAL/db.dump"
pg_restore --list "$PARTIAL/db.dump" >/dev/null
cp -a "$SERVER_ROOT/bin" "$PARTIAL/bin"
tar -C "$WEB_ROOT" -czf "$PARTIAL/web.tar.gz" .

# The final name appears only when the backup is complete.
mv "$PARTIAL" "$BACKUPS/$NAME"
echo "Backup: $BACKUPS/$NAME (schema $(cat "$BACKUPS/$NAME/schema-version"), $(du -sh "$BACKUPS/$NAME" | cut -f1))"

# Names start with a UTC timestamp, so name order is age order.
find "$BACKUPS" -mindepth 1 -maxdepth 1 -type d -name '2*' | sort -r | tail -n +$((KEEP + 1)) | xargs -r rm -rf
