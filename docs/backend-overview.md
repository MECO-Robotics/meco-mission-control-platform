# Platform architecture

The Rust binary in [backend](../backend) serves HTTP and persists the workspace. Keeping request handling, validation and mutation in one process avoids a second runtime and eliminates synchronization between a file snapshot, a database and a separate API cache.

## Request path

[main.rs](../backend/src/main.rs) assembles Axum routers, the body limit, response headers and allowed web origins. [Authentication](../backend/src/auth.rs) verifies web cookies or mobile tokens, enforces CSRF on cookie writes, and resolves roster privileges. Web and mobile credentials and preferences live in a sibling redb file ending in `.auth.redb`. The public demo and each interactive tutorial have separate in-memory stores. Restarting discards interactive tutorial edits. Mobile session activity timestamps update at most once per minute during ordinary reads. Each request still checks access, expiration and roster permissions.

[Store](../backend/src/store.rs) publishes immutable workspace snapshots. A single writer detaches edited rows, refreshes affected readiness and dependency flags, and validates changes. Readers can use the previous snapshot during the redb commit. A failed transaction leaves the published snapshot unchanged. Task rows and audit entries share a transaction with changes to other collections and private workflow state. One process owns each database.

The [task edit queue](../backend/src/tasks/queue.rs) accepts title and summary patches with optional expected values. A workspace can group up to 16 pending requests per transaction. A partial batch waits 8 ms for nearby requests. Each command checks its own actor and expected values against the preceding edits in order. Responses follow durable commit and publication. If a command rejects the draft, its group runs again as individual transactions. Storage failures fail the group. Other commands use individual transactions.

Task rows and encoded JSON share unchanged vector leaves across snapshots. The task index stores stable insertion ordinals so a deletion can shift page positions without renumbering all IDs. The first task creation builds a serial-number index per primary subsystem. Subsequent appends, replacements and removals update counts, including duplicate serials in seed data. Untracked bulk edits invalidate the index.

[Scoping](../backend/src/scope.rs) selects linked rows for a season, project or person. A task index shares encoded records and unchanged visibility and assignment indexes across edits. Each snapshot caches up to four serialized bootstrap results within 192 MiB and up to sixteen list pages within 4 MiB. The caches evict the least recently used responses. A new snapshot may reuse unfiltered task pages when the task count and visible rows are unchanged and only tasks or their audit entries changed. All other entries expire on publication. Authenticated list responses share a cache only when they depend on the workspace and query alone.

## Module ownership

- Planning handles teams, roster, risks, engineering structure, meetings, shop appointments and event packing.
- Tasks handles assignment, dependency ordering, work logs, QA, traveler records and evidence. Readiness evaluates revision-specific verification and milestone requirements.
- Inventory owns purchasing, stock, machine qualifications and fabrication. Events owns robot, battery, scouting and competition workflows. Drive reviews link observations and follow-up trials.
- Programs manages grants, sponsors, outreach and student handoffs. Insights provides dashboard, metrics, audit exports, attendance and the optional Slack home feed.
- CAD handles STEP, mapping, Onshape and media integrations. Keep the entire workspace directory together when backing up local assets. Remote object storage needs a separate backup policy.

See [deployment and recovery](../deploy/README.md) and the [API reference](api-reference.md).
