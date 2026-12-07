#!/usr/bin/env bash
# Usage: ./scripts/deploy-staging.sh user@staging-host.example
set -euo pipefail
cd "$(dirname "$0")/.."
host=${1:-${HACKAI_STAGING_SSH_TARGET:-}}
if [ -z "$host" ]; then
  echo "Usage: $0 <ssh-user@staging-host> (or set HACKAI_STAGING_SSH_TARGET locally)" >&2
  exit 2
fi
dist=".next-staging-$$"
config="tsconfig.staging-$$.json"
scratch=$(mktemp -d)
cp -p web/next-env.d.ts "$scratch/next-env.d.ts"
cleanup() {
  cp -p "$scratch/next-env.d.ts" web/next-env.d.ts
  rm -f "web/$config" "web/$config.tsbuildinfo" "web/${config%.json}.tsbuildinfo"
  rm -rf "web/$dist" "$scratch"
}
trap cleanup EXIT
cat > "web/$config" <<JSON
{"extends":"./tsconfig.json","include":["next-env.d.ts","**/*.ts","**/*.tsx","$dist/types/**/*.ts"],"exclude":["node_modules"]}
JSON
(
  cd web
  INTERNAL_API_URL=http://127.0.0.1:3300 HACKAI_NEXT_DIST_DIR="$dist" HACKAI_NEXT_TSCONFIG="$config" npm run build
)
mkdir -p "$scratch/bundle/web/$dist"
cp -R "web/$dist/standalone/." "$scratch/bundle/web/"
cp -R "web/$dist/static" "$scratch/bundle/web/$dist/"
if [ -d web/public ]; then cp -R web/public "$scratch/bundle/web/"; fi
cp deploy/staging-host.sh "$scratch/bundle/"
marker="HACKAI_STAGE_DEPLOY_OK_$$"
status=0
output=$(COPYFILE_DISABLE=1 tar --no-xattrs -C "$scratch/bundle" -czf - . | ssh -T "$host" "set -e
incoming=\$(mktemp -d /opt/hackai-stage-build.XXXXXX)
trap 'rm -rf \"\$incoming\"' EXIT
tar -xzf - -C \"\$incoming\"
mkdir -p /opt/hackai-staging
if [ -e /opt/hackai-staging/web ]; then
  systemctl stop hackai-staging-web
  mv /opt/hackai-staging/web \"\$incoming/previous-web\"
fi
mv \"\$incoming/web\" /opt/hackai-staging/web
if ! bash \"\$incoming/staging-host.sh\"; then
  systemctl stop hackai-staging-web || true
  rm -rf /opt/hackai-staging/web
  if [ -e \"\$incoming/previous-web\" ]; then
    mv \"\$incoming/previous-web\" /opt/hackai-staging/web
    systemctl start hackai-staging-web || true
  fi
  exit 1
fi
printf '\n%s\n' '$marker'") || status=$?
if ! grep -qx "$marker" <<< "$output"; then
  printf '%s\n' "$output" >&2
  exit "$((status == 0 ? 1 : status))"
fi
printf '%s\n' 'Staging API and web health checks passed.'
