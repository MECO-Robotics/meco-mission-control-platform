# Rust workspace API

This service runs the first part of the platform migration independently on loopback. Axum handles HTTP, Rust validates workspace records against the repository's [bootstrap contract](../contracts/platform/bootstrap/v1/contract.json), and bundled SQLite stores local changes. The binary embeds the schema and runs without Node or a separate database server.

## Run locally

Use a current stable Rust toolchain with edition 2024 support and a C compiler for SQLite. Run from the platform repository root. Set the Cargo cache and target directories on the project storage pool when working on the shared host.

```bash
umask 077
export MC_MENTOR_TOKEN="$(openssl rand -hex 32)"
export MC_READER_TOKEN="$(openssl rand -hex 32)"
export MC_DATABASE="$PWD/data/rust-workspace.sqlite"
mkdir -p data
cargo run --locked --release --manifest-path backend/Cargo.toml
```

The API binds to 127.0.0.1 on port 8090. Set `MC_PORT` to change the port. The default database is `workspace.sqlite` in the working directory. Only one process should own each file. Use a private file location. The local database contains unencrypted workspace data.

A new database starts with empty collections. Optionally set `MC_BOOTSTRAP_SEED` to the path of a **full, unfiltered, trusted** GET /api/bootstrap JSON document before the first launch. The platform's internal snapshot format differs from this public contract. The service uses the document only when initializing a new database and never synchronizes with a running platform. An invalid document aborts initialization and can be corrected before retrying. An existing database retains changes across restarts.

`MC_MENTOR_TOKEN` is required. `MC_READER_TOKEN` is optional. Use distinct random secrets of at least 32 visible ASCII characters. Keep them in the calling shell or a local secret store. Never embed them in a client bundle. Only the health endpoint permits anonymous requests. These credentials grant access to the entire local workspace. Selection filters control display, not access rights.

In a shell with the same credentials, create the first season and inspect the workspace.

```bash
curl -fsS http://127.0.0.1:8090/health
curl -fsS -H "Authorization: Bearer $MC_MENTOR_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"name":"Build season","startDate":"2027-01-01","endDate":"2027-12-31"}' \
  http://127.0.0.1:8090/api/seasons
curl -fsS -H "Authorization: Bearer $MC_READER_TOKEN" \
  http://127.0.0.1:8090/api/bootstrap
```

## Implemented routes

Paths below use the `/api` prefix. Either token can read. Only the mentor token can write.

| Paths | Methods |
| --- | --- |
| `/bootstrap` | GET with optional seasonId, projectId and personId |
| `/seasons` | GET, POST |
| `/projects`, `/workstreams`, `/manufacturing/processes` | GET, POST, PATCH on /{id} |
| `/tasks`, `/task-dependencies`, `/reports` | GET |
| `/members`, `/responsible-groups`, `/risks`, `/iterations`, `/artifacts`, `/milestones`, `/materials`, `/part-definitions`, `/part-instances` | GET |

Collection pages accept `page` and `pageSize` (15, 30 or 60). Manufacturing processes return the whole list. Task lists support personId. Reports and dependencies support projectId and seasonId.

## Behavior and migration limits

Season creation adds six canonical projects, the drivetrain subsystem and five mechanisms. Project names follow the project type. A workstream with linked tasks cannot move between projects until task review updates are implemented. Manufacturing process PATCH accepts `{"isActive":false}` and rejects processes referenced by tasks. New records use opaque UUIDs.

The server validates the seed and persisted collections at startup, then validates changed collections before committing a write. An exclusive SQLite writer serializes edits and stores affected collections and audit records together. Readers retain an immutable version until commit succeeds. Each version owns at most two cached bootstrap responses with a combined limit of 128 MiB. The task index stores encoded records and scope membership separately from that cache.

This slice uses the trusted document's derived task and readiness fields. Extending it to task, dependency, inventory or QA writes requires recomputing those fields and maintaining review evidence. The deployed client authentication flows, session isolation, full authorization model, integrations and remaining commands still belong to the TypeScript platform. Keep this instance isolated from the browser-facing API until those flows are implemented and tested.

## Verification

```bash
cd backend
cargo fmt --check
cargo test --locked
```

Tests use temporary SQLite files. They cover access control, scope selection, completion evidence, concurrent edits, cache invalidation, failed transactions, contract validation and restart persistence.
