#!/usr/bin/env bash
# Runs on the host as root. Returns to a backup made by deploy/backup.sh:
#   ssh <host> bash -s -- <name> < deploy/rollback.sh
#
# By default this undoes the newer migrations and keeps all data synced since.
# With --restore-data it also replaces the data with the backup's copy, and
# everything written after that backup is lost.
set -euo pipefail
umask 077

SERVER_ROOT="${HACKAI_SERVER_ROOT:-/root/hackai}"
WEB_ROOT="${HACKAI_WEB_ROOT:-/opt/hackai-web}"
ENV_FILE="${HACKAI_SERVER_ENV:-$SERVER_ROOT/config/server.env}"
BACKUPS="$SERVER_ROOT/backups"
NAME="${1:-}"
MODE="${2:-}"
if [ -z "$NAME" ] || [ ! -f "$BACKUPS/$NAME/db.dump" ] || { [ -n "$MODE" ] && [ "$MODE" != --restore-data ]; }; then
  echo "usage: rollback.sh <name> [--restore-data]; available backups:" >&2
  ls "$BACKUPS" >&2 || true
  exit 1
fi
FROM="$BACKUPS/$NAME"

set -a
# shellcheck disable=SC1090
. "$ENV_FILE"
set +a

DATABASE="$(psql "$DATABASE_URL" -Atc 'SELECT current_database()')"
cd /

systemctl stop hackai-web || true
systemctl stop hackai-server
# Whatever happens below, do not leave the site stopped.
trap 'systemctl reset-failed hackai-web || true; systemctl start hackai-server hackai-web' EXIT

SAFETY="$BACKUPS/before-rollback-$(date -u +%Y%m%dT%H%M%SZ).dump"
runuser -u postgres -- pg_dump --format=custom "$DATABASE" > "$SAFETY"
echo "Saved the current database to $SAFETY"

# Only the newer program knows how to undo its migrations, so this comes first.
"$SERVER_ROOT/bin/hackai-migrate" --undo-to "$(cat "$FROM/schema-version")"
if [ "$MODE" = --restore-data ]; then
  runuser -u postgres -- pg_restore --clean --if-exists --single-transaction \
    --exit-on-error --dbname="$DATABASE" < "$FROM/db.dump"
fi

for program in "$FROM"/bin/*; do
  install -m 0755 "$program" "$SERVER_ROOT/bin/$(basename "$program").new"
  mv "$SERVER_ROOT/bin/$(basename "$program").new" "$SERVER_ROOT/bin/$(basename "$program")"
done
find "$WEB_ROOT" -mindepth 1 -maxdepth 1 -exec rm -rf {} +
tar -C "$WEB_ROOT" -xzpf "$FROM/web.tar.gz"
echo "Rolled back to $NAME"
