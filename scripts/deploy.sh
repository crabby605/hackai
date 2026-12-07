#!/usr/bin/env bash
# Build the Linux release locally and deploy API + standalone web to production.
# Usage: ./scripts/deploy.sh [--api-only|--web-only] user@production-host.example

set -euo pipefail

API_ONLY=false
WEB_ONLY=false
if [ "${1:-}" = "--api-only" ]; then
  API_ONLY=true
  shift
elif [ "${1:-}" = "--web-only" ]; then
  WEB_ONLY=true
  shift
fi
HOST="${1:-${HACKAI_PRODUCTION_SSH_TARGET:-}}"
if [ -z "$HOST" ]; then
  echo "Usage: $0 [--api-only|--web-only] <ssh-user@production-host> (or set HACKAI_PRODUCTION_SSH_TARGET locally)" >&2
  exit 2
fi
TARGET="x86_64-unknown-linux-gnu"
API_DIR="/root/hackai/bin"
WEB_DIR="/opt/hackai-web"
PUBLIC_URL="${HACKAI_PUBLIC_URL:-https://hackai.crabby605.hackclub.app}"

# Some SSH gateways return 255 after a successful remote command. Require an
# explicit completion marker emitted only after every remote command succeeds;
# never treat a transport error alone as proof of deployment success.
run_remote() {
  local marker="HACKAI_DEPLOY_OK_$$"
  local output
  local status=0
  output=$(ssh -T "$HOST" "set -euo pipefail
$1
printf '\\n%s\\n' '$marker'") || status=$?
  if ! grep -qx "$marker" <<< "$output"; then
    printf '%s\n' "$output" >&2
    if [ "$status" -eq 0 ]; then status=1; fi
    return "$status"
  fi
  printf '%s\n' "$output" | sed "/^${marker}$/d"
}

if [ "$API_ONLY" = false ]; then
  command -v python3 >/dev/null
fi

DEPLOY_STAGE=$(mktemp -d)
WEB_BUILD_DIR=".next-deploy-$$"
WEB_TSCONFIG="tsconfig.deploy-$$.json"
cleanup_local() {
  if [ -f "$DEPLOY_STAGE/next-env.d.ts" ]; then
    cp -p "$DEPLOY_STAGE/next-env.d.ts" web/next-env.d.ts
  fi
  rm -f "web/$WEB_TSCONFIG"
  rm -f "web/$WEB_TSCONFIG.tsbuildinfo" "web/${WEB_TSCONFIG%.json}.tsbuildinfo"
  rm -rf "web/$WEB_BUILD_DIR" "$DEPLOY_STAGE"
}
trap cleanup_local EXIT

if [ "$WEB_ONLY" = false ]; then
  echo "Building API for $TARGET..."
  cargo zigbuild --release --target "$TARGET" -p hackai-server \
    --bin hackai-server --bin hackai-migrate
fi

if [ "$API_ONLY" = false ]; then
  echo "Building standalone web..."
  cp -p web/next-env.d.ts "$DEPLOY_STAGE/next-env.d.ts"
  cat >"web/$WEB_TSCONFIG" <<EOF
{
  "extends": "./tsconfig.json",
  "include": [
    "next-env.d.ts",
    "**/*.ts",
    "**/*.tsx",
    "$WEB_BUILD_DIR/types/**/*.ts",
    "$WEB_BUILD_DIR/dev/types/**/*.ts"
  ],
  "exclude": ["node_modules"]
}
EOF
  (
    cd web
    HACKAI_NEXT_DIST_DIR="$WEB_BUILD_DIR" \
      HACKAI_NEXT_TSCONFIG="$WEB_TSCONFIG" \
      INTERNAL_API_URL="http://127.0.0.1:3000" npm run build
  )
fi

REMOTE_STAGE="/tmp/hackai-deploy-$$"
REMOTE_WEB_STAGE="$WEB_DIR.stage-$$"
REMOTE_WEB_BACKUP="$WEB_DIR.previous"
rollback_api() {
  if [ "$WEB_ONLY" = false ]; then
    run_remote "if [ -e '$API_DIR/hackai-server.previous' ]; then
  mv '$API_DIR/hackai-server.previous' '$API_DIR/hackai-server'
  systemctl restart hackai-server
fi
rm -rf '$REMOTE_STAGE'"
  fi
}
if [ "$WEB_ONLY" = false ]; then
  cp "target/$TARGET/release/hackai-server" "$DEPLOY_STAGE/"
  cp "target/$TARGET/release/hackai-migrate" "$DEPLOY_STAGE/"
fi
if [ "$API_ONLY" = false ]; then
  mkdir -p "$DEPLOY_STAGE/web/$WEB_BUILD_DIR"
  cp -R "web/$WEB_BUILD_DIR/standalone/." "$DEPLOY_STAGE/web/"
  cp -R "web/$WEB_BUILD_DIR/static" "$DEPLOY_STAGE/web/$WEB_BUILD_DIR/"
  if [ -d web/public ]; then cp -R web/public "$DEPLOY_STAGE/web/"; fi
fi

if [ "$WEB_ONLY" = false ]; then
echo "Deploying API to $HOST:$API_DIR..."
# Stage outside the live binary directory, then atomically replace the server
# during restart. Writing over a running executable fails with ETXTBSY.
run_remote "if [ -e '$API_DIR/hackai-server.previous' ]; then echo 'A previous API rollback is still present; restore or remove it before deploying.' >&2; exit 1; fi
mkdir -p '$REMOTE_STAGE'"
if ! COPYFILE_DISABLE=1 tar --no-xattrs -C "$DEPLOY_STAGE" -cf - hackai-server hackai-migrate | \
  run_remote "tar -xf - -C '$REMOTE_STAGE'"; then
  run_remote "rm -rf '$REMOTE_STAGE'" || true
  echo "Could not upload the API binaries." >&2
  exit 1
fi
fi
if [ "$API_ONLY" = false ]; then
  echo "Deploying web to $HOST:$WEB_DIR..."
  if ! run_remote "if [ -e '$REMOTE_WEB_BACKUP' ]; then echo 'A previous web rollback is still present; restore or remove it before deploying.' >&2; exit 1; fi
rm -rf '$REMOTE_WEB_STAGE'
mkdir -p '$REMOTE_WEB_STAGE'"; then
    if ! rollback_api; then
      echo "API rollback failed after web staging failed." >&2
    fi
    exit 1
  fi
  if ! COPYFILE_DISABLE=1 tar --no-xattrs -C "$DEPLOY_STAGE/web" -czf - . | \
    run_remote "tar -xzf - -C '$REMOTE_WEB_STAGE'"; then
    run_remote "rm -rf '$REMOTE_WEB_STAGE'" || true
    if ! rollback_api; then
      echo "API rollback failed after web staging failed." >&2
    fi
    exit 1
  fi
fi

if [ "$WEB_ONLY" = false ]; then
if ! run_remote 'set -euo pipefail
cp /root/hackai/bin/hackai-server /root/hackai/bin/hackai-server.previous
mv '"$REMOTE_STAGE"'/hackai-server /root/hackai/bin/hackai-server
mv '"$REMOTE_STAGE"'/hackai-migrate /root/hackai/bin/hackai-migrate
if ! systemctl restart hackai-server; then
  mv /root/hackai/bin/hackai-server.previous /root/hackai/bin/hackai-server
  systemctl restart hackai-server || true
  exit 1
fi
if ! curl --connect-timeout 2 --max-time 5 --retry 20 --retry-connrefused --retry-delay 1 --retry-max-time 30 -fsS http://127.0.0.1:3000/healthz >/dev/null; then
  echo "API did not become ready after restart; restoring the previous binary." >&2
  mv /root/hackai/bin/hackai-server.previous /root/hackai/bin/hackai-server
  systemctl restart hackai-server
  exit 1
fi
health=$(curl --max-time 10 --retry 5 --retry-connrefused --retry-delay 1 -fsS http://127.0.0.1:3000/api/v1/health) || health=""
if [[ "$health" != *\"status\":\"operational\"* ]]; then
  echo "API health endpoint did not report operational status; restoring the previous binary." >&2
  mv /root/hackai/bin/hackai-server.previous /root/hackai/bin/hackai-server
  systemctl restart hackai-server
  exit 1
fi
if ! systemctl is-active --quiet hackai-server; then
  mv /root/hackai/bin/hackai-server.previous /root/hackai/bin/hackai-server
  systemctl restart hackai-server || true
  exit 1
fi
rm -rf '"$REMOTE_STAGE"'
'; then
  if ! rollback_api; then
    echo "API rollback failed after API activation failed." >&2
  fi
  exit 1
fi
fi
if [ "$API_ONLY" = false ]; then
  if ! run_remote "set -euo pipefail
if [ -e '$WEB_DIR' ]; then mv '$WEB_DIR' '$REMOTE_WEB_BACKUP'; fi
if ! mv '$REMOTE_WEB_STAGE' '$WEB_DIR'; then
  if [ -e '$REMOTE_WEB_BACKUP' ]; then mv '$REMOTE_WEB_BACKUP' '$WEB_DIR'; fi
  exit 1
fi
if ! systemctl restart hackai-web; then
  rm -rf '$WEB_DIR'
  if [ -e '$REMOTE_WEB_BACKUP' ]; then mv '$REMOTE_WEB_BACKUP' '$WEB_DIR'; systemctl start hackai-web; fi
  exit 1
fi
if ! systemctl is-active --quiet hackai-web || ! curl --retry 10 --retry-connrefused --retry-delay 1 -fsS http://127.0.0.1:3001/status >/dev/null; then
  systemctl stop hackai-web || true
  rm -rf '$WEB_DIR'
  if [ -e '$REMOTE_WEB_BACKUP' ]; then mv '$REMOTE_WEB_BACKUP' '$WEB_DIR'; systemctl start hackai-web; fi
  exit 1
fi"; then
    if ! rollback_api; then
      echo "API rollback failed after web activation failed." >&2
    fi
    exit 1
  fi
fi

if ! curl -fsS --max-time 15 "${PUBLIC_URL%/}/healthz" >/dev/null; then
  if [ "$API_ONLY" = false ]; then
    if ! run_remote "systemctl stop hackai-web || true
rm -rf '$WEB_DIR'
if [ -e '$REMOTE_WEB_BACKUP' ]; then mv '$REMOTE_WEB_BACKUP' '$WEB_DIR'; systemctl start hackai-web; fi"; then
      echo "Web rollback failed after public health check failed." >&2
    fi
  fi
  if ! rollback_api; then
    echo "API rollback failed after public health check failed." >&2
  fi
  exit 1
fi
if [ "$API_ONLY" = false ]; then
  if ! python3 scripts/check_web_release.py "$PUBLIC_URL"; then
    if ! run_remote "systemctl stop hackai-web || true
rm -rf '$WEB_DIR'
if [ -e '$REMOTE_WEB_BACKUP' ]; then mv '$REMOTE_WEB_BACKUP' '$WEB_DIR'; systemctl start hackai-web; fi"; then
      echo "Web rollback failed after asset check failed." >&2
    fi
    if ! rollback_api; then
      echo "API rollback failed after asset check failed." >&2
    fi
    exit 1
  fi
  run_remote "rm -rf '$REMOTE_WEB_BACKUP'"
fi
if [ "$WEB_ONLY" = false ]; then
  run_remote "rm -f '$API_DIR/hackai-server.previous'; rm -rf '$REMOTE_STAGE'"
fi

echo "Deployment complete: $PUBLIC_URL"
