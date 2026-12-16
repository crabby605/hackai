# HackAI staging

Staging runs on the HackAI host with its own PostgreSQL database, Unix user, signing key, and systemd units. The API listens on loopback port 3300 and the web app on loopback port 3301.

## Deploy and connect

From the repository, install web dependencies (`cd web && npm ci`), then run:

```sh
./scripts/deploy-staging.sh user@staging-host.example
```

The script builds the web checkout against the staging API address and takes a copy of the deployed API binary. Both staging services must pass health checks before it reports success. For API changes, stage the intended binary on the host before opening staging to other testers.

Open a tunnel from your machine:

```sh
ssh -N -L 3301:127.0.0.1:3301 user@staging-host.example
```

Visit [staging](http://127.0.0.1:3301/status). For browser sign-in, register a separate staging OAuth client with `http://127.0.0.1:3301/callback` and set its credentials in `/etc/hackai-staging/api.env` on the host. Restart `hackai-staging-api` after changing those settings.

## Add QA fixtures

`scripts/local_demo_seed.py` is kept out of Git, so get a copy from a maintainer first.

```sh
python3 scripts/local_demo_seed.py --remote user@staging-host.example --apply
```

This imports the QA fixtures only into `hackai_staging`. Keep test accounts and activity in that database.
