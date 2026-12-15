# Platform architecture

The Rust binary in [backend](../backend) serves HTTP and persists the workspace. Keeping request handling, validation and mutation in one process avoids a second runtime and eliminates synchronization between a file snapshot, a database and a separate API cache.

## Request path

[main.rs](../backend/src/main.rs) assembles Axum routers, the body limit, response headers and allowed web origins. [Authentication](../backend/src/auth.rs) verifies web cookies or mobile tokens, enforces CSRF on cookie writes, and resolves roster privileges. Web and mobile credentials and preferences live in a sibling SQLite file ending in `.auth.sqlite`. The public demo and each interactive tutorial have separate in-memory stores. Restarting discards interactive tutorial edits.

[Store](../backend/src/store.rs) gives readers a consistent immutable workspace. Writers take the exclusive writer lock, copy changed collections, recompute readiness and dependency flags, validate changed public arrays, and commit them together with private workflow state. A failed transaction leaves the published version unchanged. One process owns the SQLite file. Multiple replicas require a different storage and publication strategy.

[Scoping](../backend/src/scope.rs) selects linked rows for a season, project or person. A published workspace holds a task index and up to two serialized bootstrap results within a 128 MiB cache. Each publication starts with an empty response cache. The previous workspace remains available to in-flight readers. Large writes can still require serialization of an entire changed collection.

## Module ownership

- Planning handles teams, roster, risks, engineering structure, meetings, shop appointments and event packing.
- Tasks handles assignment, dependency ordering, work logs, QA, traveler records and evidence. Readiness evaluates revision-specific verification and milestone requirements.
- Inventory owns purchasing, stock, machine qualifications and fabrication. Events owns robot, battery, scouting and competition workflows. Drive reviews link observations and follow-up trials.
- Programs manages grants, sponsors, outreach and student handoffs. Insights provides dashboard, metrics, audit exports, attendance and the optional Slack home feed.
- CAD handles STEP, mapping, Onshape and media integrations. Keep the entire workspace directory together when backing up local assets. Remote object storage needs a separate backup policy.

See [deployment and recovery](../deploy/README.md) and the [API reference](api-reference.md).
