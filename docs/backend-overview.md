# Platform architecture

The Rust binary in [backend](../backend) serves HTTP and persists the workspace. Keeping request handling, validation and mutation in one process avoids a second runtime and eliminates synchronization between a file snapshot, a database and a separate API cache.

## Request path

[main.rs](../backend/src/main.rs) assembles Axum routers, the body limit, response headers and allowed web origins. [Authentication](../backend/src/auth.rs) verifies web cookies or mobile tokens, enforces CSRF on cookie writes, and resolves roster privileges. Web and mobile credentials and preferences live in a sibling SQLite file ending in `.auth.sqlite`. The public demo and each interactive tutorial have separate in-memory stores. Restarting discards interactive tutorial edits. Mobile session activity timestamps update at most once per minute during ordinary reads. Each request still checks access, expiration and roster permissions.

[Store](../backend/src/store.rs) publishes immutable workspace snapshots. A single writer detaches edited rows, refreshes affected readiness and dependency flags, and validates changes. Readers can use the previous snapshot during the SQLite commit. A failed transaction leaves the published snapshot unchanged. Task rows and audit entries share a transaction with changes to other collections and private workflow state. One process owns each database.

[Scoping](../backend/src/scope.rs) selects linked rows for a season, project or person. A task index shares encoded records and unchanged visibility and assignment indexes across edits. Each snapshot caches up to four serialized bootstrap results within 192 MiB and up to sixteen list pages within 4 MiB. The caches evict the least recently used responses and start empty after any committed mutation. Authenticated list responses share a cache only when they depend on the workspace and query alone.

## Module ownership

- Planning handles teams, roster, risks, engineering structure, meetings, shop appointments and event packing.
- Tasks handles assignment, dependency ordering, work logs, QA, traveler records and evidence. Readiness evaluates revision-specific verification and milestone requirements.
- Inventory owns purchasing, stock, machine qualifications and fabrication. Events owns robot, battery, scouting and competition workflows. Drive reviews link observations and follow-up trials.
- Programs manages grants, sponsors, outreach and student handoffs. Insights provides dashboard, metrics, audit exports, attendance and the optional Slack home feed.
- CAD handles STEP, mapping, Onshape and media integrations. Keep the entire workspace directory together when backing up local assets. Remote object storage needs a separate backup policy.

See [deployment and recovery](../deploy/README.md) and the [API reference](api-reference.md).
