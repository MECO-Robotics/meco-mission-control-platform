# Platform deployment and recovery

Run commands from the deployment root. Copy `.env.production.example` to
`.env.production`, replace example credentials and origins, and restrict the
file to the deploying user. The VPS workflow replaces this file from the
`PRODUCTION_ENV_FILE` secret and configured mail overrides on each deployment.
The VPS workflow sets `CORS_ORIGIN` to the HTTPS origin served by the web
proxy (`https://meco-pm.duckdns.org`). Set the GitHub Actions variable
`VPS_WEB_ORIGINS` to override it with a comma-separated list of trusted HTTPS
origins. Other Compose installations use their own `.env.production`.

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
`workspace` volume holds the SQLite workspace, authentication database and
local attachments. An empty volume initializes a fresh workspace. External
object storage has its own lifecycle.

Before the first Rust rollout, the workflow archives the installed Postgres
stack's application data and SQL dump under `/opt/pm-backups/server`. Both
must succeed before syncing files. Keep those archives with the previous
deployment for rollback. The new SQLite service starts with a fresh volume.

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
