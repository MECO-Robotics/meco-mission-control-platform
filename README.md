# Mission Control platform

The web and mobile clients use one Rust HTTP service. Axum handles requests, redb persists workspace and identity data, and the binary embeds the [shared JSON schema](contracts/platform/bootstrap/v1/contract.json). A single service process owns each workspace directory.

## Local development

Install stable Rust with edition 2024 support and a C compiler. Keep Cargo's cache and build output on project storage. From this repository run

```sh
umask 077
mkdir -p data/local
export NODE_ENV=development MC_ALLOW_DEV_BYPASS=1 MC_PORT=8080
export MC_DATABASE="$PWD/data/local/workspace.redb"
cargo run --locked --manifest-path backend/Cargo.toml
```

Check `curl --fail http://127.0.0.1:8080/health`. The API defaults to loopback on port 8090. The web development proxy expects 8080. Run the browser-facing web server only from the default web checkout. The development login offers student and mentor sessions. Keep it on loopback. Public visitors can request the synthetic demo with `GET /api/bootstrap?seasonId=default-season`.

The public demo and tutorial share the April 8, 2026 snapshot in `backend/tutorial.json`. Orlando has ended and Tallahassee travel starts April 15. Keep recorded activity through April 8, including work logs, attendance and inventory movements. Scheduled work and expected deliveries can extend beyond that day. Move the web demo calendar with the seed when changing this cutoff. The signed-in workspace keeps its own dates and data.

The binary reads process environment variables. See [.env.example](.env.example) for the names. Set `CORS_ORIGIN` to the exact comma-separated web origins. Local HTTP tools can use a random `MC_MENTOR_TOKEN` and an optional distinct `MC_READER_TOKEN`, each at least 32 visible ASCII characters, as bearer tokens. These tokens do not grant a roster identity or signing authority.

Production requires HTTPS web origins and Google or mail configuration. Set `AUTH_BOOTSTRAP_ADMIN_EMAIL` to a verified account in the hosted domain before first sign-in. Use that account to create the first roster administrator and remove the setting. A roster assignment takes precedence. See [deployment and recovery](deploy/README.md).

## Optional local drafting on Unix

The API looks for a private llama.cpp socket at `data/assist/drafts.sock` relative to its working directory. Set `MODEL` to a local GGUF instruction model supporting structured JSON. Run as the API user from the platform checkout.

```sh
umask 077
mkdir -p data/assist
llama-server -m "$MODEL" --alias frc-drafts --host "$PWD/data/assist/drafts.sock" --parallel 1 --device none -t 6 -c 4096 --reasoning off --no-webui --sleep-idle-seconds 300 --log-disable
```

Use a short path within the OS socket length limit. Stop the model process to release memory. Remove its socket after shutdown if the runtime leaves it behind. Manual workflows continue without the socket. No model or external API key is bundled.

A linked member or mentor can check availability with GET `/api/drafts` and submit `kind` (task or recap) and `text` to POST on the same route. The server limits input to 6000 UTF-8 bytes and one concurrent request. Only the supplied text goes to inference. The model has no workspace commands. Review the returned text before use. Keep model logging disabled for team notes.

## Workspace storage

The service stores workspace records in redb and keeps authentication data
in a separate file with `.auth.redb` appended to `MC_DATABASE`. A write
transaction commits task changes, audit entries and related workspace state
before publishing a new snapshot. Stop the service before copying the entire
workspace directory, including local attachments and both databases.

## Data and resets

A new database starts with the shared vendor, work type and manufacturing catalogs. Creating a season adds its six project scopes. To initialize a new file with a complete bootstrap document, set `MC_BOOTSTRAP_SEED` to a private JSON file before starting the service. It is ignored once initialized. A bootstrap export excludes session credentials, auxiliary workflow history, and files. Use a whole-directory backup for recovery.

The redb service does not import SQLite workspace or authentication data. Start with a fresh directory and sign in again. To reset the disposable workspace from the example above, stop the service, then run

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

### Revision previews and batch reinspection

For users who can edit parts, the revision dispositions read includes a preview of the saved revision, affected work and evidence. A part edit can include its `revisionBasis`. The server recomputes the impact inside the edit transaction and rejects a stale preview with HTTP 409. The preview is advisory for callers that omit the basis. The bootstrap contract is unchanged.

A batch traveler now returns open holds with their remaining quantities. A move from rework requires the originating movement's `holdId` and a nonblank note recording the corrective check or scrap reason. The requested quantity must fit that hold at that operation. A move from waiting must omit `holdId`. Ship the web and platform changes together. Previously recorded rework exits without hold references cannot be reconstructed by this traveler. Use a fresh disposable development workspace for those records. No automatic reset runs.

## Attendance

Mentors and administrators can POST to `/api/meetings/{meetingId}/attendance` with `{"date":"2026-01-10","startOffsetMinutes":-300,"currentOffsetMinutes":-300,"entries":[{"memberId":"a","previousHours":null,"totalHours":2}]}`. Submit confirmed daily totals across meetings. Supply the previous total for corrections, including zero to remove credited hours. Writes are atomic and retries with identical totals have no effect. The meeting must start on that date within its season and the day cannot be later than today in the reviewing calendar. Send minutes east of UTC at the meeting start and at submission. The server checks zoned timestamps against the supplied offset. Floating local times keep their calendar date. The first confirmation fills a missing meeting date so another reviewer cannot credit a different day. The member and date identify the attendance record independently of later calendar edits.

A work log with a photo can move to another task only after explicit unlinking. Set photoUrl to the empty string on the move or in a prior edit. Unlinking keeps the file in storage.

Mentors and admins can send only changed shipping fields (`trackingNumber`, `trackingUrl`, `expectedDeliveryDate`) to the purchase transition endpoint after approval. Omit `orderStatus` to keep the current status.

Countable materials use whole quantities for orders, receiving, stock movements, physical counts and event spare reservations, releases and usage. Change units only at a known zero balance with no linked purchases. The unit labels each, ea, pc, pcs, piece, unit, kit, pack, set, box and case are countable, including the regular plurals of the last seven. Other units permit fractions.

Outreach activities accept optional numeric durationHours, volunteerHours and whole estimatedReach alongside participant visits and volunteer shifts. Award snapshots freeze these values with the source. Omitted values remain unknown. A signed grant packet includes an optional metric total only if every included activity supplied that metric.
