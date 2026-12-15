# Reviewing STEP uploads

Export the master assembly as a STEP exchange file with the assembly hierarchy intact. Distinct, consistent names and part numbers make repeated exports easier to compare. A flattened export cannot recover the original nesting.

The Rust handlers in `backend/src/cad/step.rs` and `backend/src/cad/review.rs` use the workspace session. Leads, mentors and admins can import files and change mappings. Browser writes require the session CSRF header and an allowed origin. Tutorials cannot store external files.

## Import

POST `/api/cad/step-imports` accepts multipart form data with a `file` ending in `.stp` or `.step`. Optional fields are `projectId`, `seasonId`, `label` and `optimizedModel`. The preview must be a GLB v2 file with MIME type `model/gltf-binary`. For JSON requests, send `fileName` and `fileText` in place of the file fields.

The response includes `importRun`, `snapshot`, `summary` and `warnings`. Use POST `/api/cad/step-imports/debug-parse` for a parse summary without saving the upload. The parser reads products, definitions, formation references, assembly occurrences and quantities. It skips geometry. The browser can display a supplied GLB or download the original STEP.

| GET path under `/api/cad` | Result |
| --- | --- |
| `/import-runs`, `/snapshots` | History filtered by project, season, source or status |
| `/import-runs/{id}`, `/snapshots/{id}` | Run details or snapshot summary |
| `/assets/{uploadedFileId}/source` | Original STEP bytes |
| `/optimized-preview?projectId=…&seasonId=…` | Latest matching uploaded GLB |

Keep the SQLite workspace and the adjacent `cad/` directory together. SQLite stores records and mappings. Files are addressed by generated IDs. Preserve both locations when moving a workspace.

## Review

Use the following paths under `/api/cad/snapshots/{id}`.

1. GET `/tree` and `/mappings` group repeated occurrences of one definition under the same parent. Use `?groupInstances=false` to inspect individual occurrences. A group with mixed decisions needs review.
2. GET `/hierarchy-review` shows assembly decisions and part summaries. GET `/part-match-proposals` ranks exact part numbers and normalized names before token matches. Check suggested and ambiguous candidates manually.
3. POST `/mappings/apply` with `updates` using a mapping ID or the group's `sourceIds`. POST `/hierarchy-review/apply` accepts `decisions`, `assemblyDecisions` and `partMatchConfirmations`. Set `applyToFuture` to propose the same target on later uploads. Manage individual rules with POST `/api/cad/mapping-rules` and PATCH `/api/cad/mapping-rules/{id}`.
4. GET `/diff` compares the previous snapshot for this project and season. It reports additions, removals, moves, quantity changes and mapping changes. Signatures use names and occurrence order. Renaming or reordering identical entries can change their apparent identity.
5. POST `/finalize` with `{}` after confirming non-root assemblies. Unresolved assemblies cause HTTP 409 unless the reviewer sets `allowUnresolved` to true. Invalid target references always block finalization. Finalized mappings are immutable. Upload a new snapshot to revise them.

Finalizing records a review decision. Planning inventory and ownership remain separate. The importer does not create planning records from unmatched parts.

## Limits and verification

`CAD_STEP_UPLOAD_MAX_BYTES` defaults to 32 MiB per file with a 64 MiB configurable ceiling. `CAD_STEP_PARSER_MAX_CONCURRENCY` defaults to two uploads with a ceiling of eight. The parser caps expanded graphs at 12,000 occurrences and 40 levels of nesting. Exports lacking readable products, cyclic graphs and unsupported references fail validation.

Run `cargo test --offline cad::` from `backend/` after fetching dependencies. Tests exercise repeated occurrences, quantity parsing, review permissions, finalization, restart persistence and comparison of successive uploads.
