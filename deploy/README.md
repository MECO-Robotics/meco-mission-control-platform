# Platform deployment and recovery

Run commands from the deployment root. Copy `.env.production.example` to
`.env.production`, replace example credentials and origins, and restrict the
file to the deploying user. The VPS workflow replaces this file from the
`PRODUCTION_ENV_FILE` secret and configured mail overrides on each deployment.
The VPS workflow sets `CORS_ORIGIN` to the HTTPS origin served by the web
proxy (`https://meco-pm.duckdns.org`). Set the GitHub Actions variable
`VPS_WEB_ORIGINS` to override it with a comma-separated list of trusted HTTPS
origins. Other Compose installations use their own `.env.production`.

After rotating `AUTH_EMAIL_SMTP_USER` or `AUTH_EMAIL_SMTP_PASS` in GitHub,
deploy the backend to apply the new credentials. Run **Check Brevo SMTP on VPS**
on `main` afterward to verify the running app's settings without sending mail.

If startup stops before authentication initializes, the next rollout archives
the stopped volume as `pm-server-recovery-*.tgz` for inspection. These
archives can lack the authentication database and are separate from complete
workspace backups.

```sh
chmod 600 .env.production
docker compose --env-file .env.production -f docker-compose.prod.yml up --build --wait
```

The container listens on port 8080. The host publishes only to loopback on
`PUBLIC_PORT`. Use a trusted TLS proxy for public traffic. The named
`workspace_redb` volume holds `workspace.redb`, `workspace.redb.auth.redb` and
local attachments. An empty volume initializes a fresh workspace. External
object storage has its own lifecycle.

The first redb rollout starts fresh. Sign in again and follow the
[administrator setup](../README.md#local-development). The workflow runs
the installed backup tools before syncing files. Keep the previous deployment,
environment and backups for rollback. The old SQLite `workspace` volume stays
separate. Only restore older archives with the matching application version.
For an installed Postgres stack, retain both the application data and SQL dump.

## Save a backup

```sh
deploy/workspace.sh backup "/opt/pm-backups/server/workspace-$(date -u +%Y%m%dT%H%M%SZ).tgz"
```

The script stops the app briefly, archives the whole volume and starts the app
again. Treat archives as secrets. Keep independent copies off host. Before
updating an existing deployment the workflow also saves the application files
and environment separately under `/opt/pm-backups/server`.

## Recover into a fresh project

Use the matching application revision, a trusted archive and its environment
file. Stop the existing Compose project with `down` and keep its volumes.
Set a new, unused project name so the original workspace remains available.

```sh
docker compose --env-file .env.production -f docker-compose.prod.yml down
export COMPOSE_PROJECT_NAME=pm-server-recovered
docker compose --env-file .env.production -f docker-compose.prod.yml build app
deploy/workspace.sh restore /path/to/workspace.tgz
docker compose --env-file .env.production -f docker-compose.prod.yml up --wait
```

Check the health endpoint and a known workspace record. After verification,
persist the new project name in `.env.production` and the deployment secret.
Restore refuses to replace a running app or overwrite a populated volume.
