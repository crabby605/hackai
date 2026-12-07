#!/usr/bin/env bash
# Run on the HackAI host after uploading a staging standalone web build.
set -euo pipefail
stage=/opt/hackai-staging
stage_user=hackai-staging
stage_db=hackai_staging

if ! id "$stage_user" >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin "$stage_user"
fi
runuser -u postgres -- psql -X -v ON_ERROR_STOP=1 -d postgres <<'SQL'
SELECT 'CREATE ROLE "hackai-staging" LOGIN'
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'hackai-staging') \gexec
SELECT 'CREATE DATABASE hackai_staging OWNER "hackai-staging"'
WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'hackai_staging') \gexec
REVOKE CONNECT ON DATABASE hackai_staging FROM PUBLIC;
SQL
install -d -m 755 "$stage/bin"
install -m 755 /root/hackai/bin/hackai-server "$stage/bin/hackai-server"
install -d -m 750 /etc/hackai-staging
if [ ! -e /etc/hackai-staging/api.env ]; then
  umask 077
  cat > /etc/hackai-staging/api.env <<ENV
DATABASE_URL=postgresql://hackai-staging@localhost/hackai_staging?host=%2Fvar%2Frun%2Fpostgresql
HACKAI_BIND_ADDRESS=127.0.0.1:3300
FRONTEND_URL=http://127.0.0.1:3301
HACKAI_PUBLIC_URL=http://127.0.0.1:3301
HC_AUTH_REDIRECT_URI=http://127.0.0.1:3301/callback
SESSION_SIGNING_KEY=$(openssl rand -hex 32)
ENV
fi
cat > /etc/systemd/system/hackai-staging-api.service <<'UNIT'
[Unit]
Description=HackAI staging API
After=network.target postgresql.service

[Service]
User=hackai-staging
WorkingDirectory=/opt/hackai-staging
EnvironmentFile=/etc/hackai-staging/api.env
ExecStart=/opt/hackai-staging/bin/hackai-server
Restart=on-failure
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
UNIT
cat > /etc/systemd/system/hackai-staging-web.service <<'UNIT'
[Unit]
Description=HackAI staging web
After=hackai-staging-api.service
Requires=hackai-staging-api.service

[Service]
User=hackai-staging
WorkingDirectory=/opt/hackai-staging/web
Environment=HOSTNAME=127.0.0.1 PORT=3301 NODE_ENV=production INTERNAL_API_URL=http://127.0.0.1:3300
ExecStart=/usr/bin/node server.js
Restart=on-failure
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable hackai-staging-api hackai-staging-web
systemctl restart hackai-staging-api
curl --retry 10 --retry-connrefused --retry-delay 1 -fsS http://127.0.0.1:3300/healthz
systemctl restart hackai-staging-web
curl --retry 10 --retry-connrefused --retry-delay 1 -fsS http://127.0.0.1:3301/healthz
