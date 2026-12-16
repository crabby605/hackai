#!/bin/sh
set -eu
export PATH=/root/.cargo/bin:/usr/local/bin:/usr/bin:/bin

LOCK=/run/lock/hackai-auto-update.lock
exec 9>"$LOCK"
flock -n 9 || exit 0

REPO=/root/hackai-git
cd "$REPO"
git fetch --quiet origin main
old=$(git rev-parse HEAD)
new=$(git rev-parse origin/main)
[ "$old" = "$new" ] && exit 0
# After a failure, go back so the next run tries this update again.
trap 'git -C "$REPO" reset --hard --quiet "$old"' EXIT
git reset --hard --quiet origin/main

# Build everything before touching what is live.
cargo build --release -p hackai-server --bin hackai-server --bin hackai-migrate >/root/hackai-src/build.log 2>&1
cd web
npm ci --ignore-scripts >/root/hackai-src/web-install.log 2>&1
npm run build >/root/hackai-src/web-build.log 2>&1

bash "$REPO/deploy/backup.sh" "$(date -u +%Y%m%dT%H%M%SZ)-$(git rev-parse --short "$old")"
# rollback.sh needs the matching hackai-migrate to undo newer migrations.
for program in hackai-server hackai-migrate; do
  install -m 0755 "$REPO/target/release/$program" "/root/hackai/bin/$program"
done
systemctl stop hackai-web.service
rm -rf /opt/hackai-web/.next /opt/hackai-web/node_modules /opt/hackai-web/server.js
cp -a .next/standalone/. /opt/hackai-web/
install -d -o hackai -g hackai /opt/hackai-web/.next
cp -a .next/static /opt/hackai-web/.next/
chown -R hackai:hackai /opt/hackai-web
systemctl start hackai-web.service
systemctl restart hackai-server.service
trap - EXIT
printf '%s updated to %s\n' hackai "$new"
