# Mission Control platform

The web and mobile clients use one Rust HTTP service. Axum handles requests, bundled SQLite persists workspace and identity data, and the binary embeds the [shared JSON schema](contracts/platform/bootstrap/v1/contract.json). A single service process owns each workspace directory.

## Local development

Install stable Rust with edition 2024 support and a C compiler. Keep Cargo's cache and build output on project storage. From this repository run

```sh
umask 077
mkdir -p data/local
export NODE_ENV=development MC_ALLOW_DEV_BYPASS=1 MC_PORT=8080
export MC_DATABASE="$PWD/data/local/workspace.sqlite"
cargo run --locked --manifest-path backend/Cargo.toml
```

Check `curl --fail http://127.0.0.1:8080/health`. The API defaults to loopback on port 8090. The web development proxy expects 8080. Run the browser-facing web server only from the default web checkout. The development login offers student and mentor sessions. Keep it on loopback. Public visitors can request the synthetic demo with `GET /api/bootstrap?seasonId=default-season`.

The binary reads process environment variables. See [.env.example](.env.example) for the names. Set `CORS_ORIGIN` to the exact comma-separated web origins. Local HTTP tools can use a random `MC_MENTOR_TOKEN` and an optional distinct `MC_READER_TOKEN`, each at least 32 visible ASCII characters, as bearer tokens. These tokens do not grant a roster identity or signing authority.

Production requires HTTPS web origins and Google or mail configuration. Set `AUTH_BOOTSTRAP_ADMIN_EMAIL` to a verified account in the hosted domain before first sign-in. Use that account to create the first roster administrator and remove the setting. A roster assignment takes precedence. See [deployment and recovery](deploy/README.md).

## Workspace storage

The workspace uses SQLite write-ahead logging with full synchronization.
Task edits reuse the JSON encoded for the read index. Each task keeps a
stable database key when a neighboring task is removed. Audit entries are
append-only. An explicit change to task order can rebuild the task table.
Other collections still use one JSON value each.

On first open, the service moves the SQLite task and audit arrays into
individual rows in one transaction. Allow extra disk space for the larger
tables and the write-ahead log. Stop the service and back up the entire
data directory before upgrading. An older binary requires restoring the
pre-upgrade backup. No reseed is needed.

## Data and resets

A new database starts with the shared vendor, work type and manufacturing catalogs. Creating a season adds its six project scopes. To initialize a new file with a complete bootstrap document, set `MC_BOOTSTRAP_SEED` to a private JSON file before starting the service. It is ignored once initialized. A bootstrap export excludes session credentials, auxiliary workflow history, and files. Use a whole-directory backup for recovery.

This release replaces the TypeScript service, PostgreSQL sessions, and JSON snapshots. It does not import legacy databases. Start with a fresh directory and sign in again. To reset the disposable workspace from the example above, stop the service, then run

```sh
mv data/local "data/local-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -m 700 data/local
unset MC_BOOTSTRAP_SEED
cargo run --locked --manifest-path backend/Cargo.toml
```

## Development references

- [Contributing and validation](CONTRIBUTING.md)
- [Runtime architecture](docs/backend-overview.md)
- [API behavior](docs/api-reference.md) and [method inventory](contracts/platform/routes.txt)
- [Contract changes](contracts/platform/README.md)
- [CAD](docs/cad-step-mapping.md) and [Onshape](docs/onshape-integration.md)
