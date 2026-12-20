# API Reference

The [route inventory](../contracts/platform/routes.txt) lists registered methods. Axum applies response security headers. Authenticated routes return private, non-cacheable responses. Workspace routes require an internal account except for the synthetic public bootstrap.

## Competition alliance selection

`GET /api/milestones/:eventId/scouting/selection` returns the competition's role-based rankings, invitation history and current target role. The corresponding POST requires a signed-in active lead, mentor or administrator. Ranking, removing, changing roles, recording an invitation and correcting an invitation share a board revision. A correction references the current invitation for that team and requires a reason.

## Match queue briefs

The competition scouting match-briefs endpoint supports GET and POST. Lead signers set three-team lineups, reopen briefs or issue a queue card. Event crew record each proposed start, opening, role, fallback and named agreement. Each updated plan or replacement retires all current confirmations. Historical issued cards reproduce the signed state.

## Season scouting forms

The competition scouting forms endpoint accepts signed publications from an active lead. Each issued worksheet binds its event and scout to an immutable metric definition. Imports enforce the bound definition, and reissuing the same worksheet key always returns its original form. Compatible metrics share an immutable identity, definition, type and unit across revisions.

## Conventions

- Collection responses usually use `{ items, pagination? }`.
- Create responses usually return `201` with `{ item }` or a domain-specific result envelope.
- Invalid commands return `400`. Malformed HTTP bodies can also produce extractor errors.
- Missing records return `404`.
- Protected API requests are rate limited by the `API_RATE_LIMIT_*` environment settings.
- Auth and email-auth routes use separate `AUTH_RATE_LIMIT_*` and `AUTH_EMAIL_RATE_LIMIT_*` budgets.

## Health

- `GET /health`: unauthenticated process health check with service name and timestamp.

## Authentication

- `GET /api/auth/config`: public auth configuration for the frontend.
- `POST /api/auth/email/start`: sends an email sign-in code when email delivery is configured.
- `POST /api/auth/web/google`: verifies a Google credential and creates a revocable HttpOnly-cookie web session.
- `POST /api/auth/web/email/verify`: verifies an email code and creates a revocable HttpOnly-cookie web session.
- `POST /api/auth/web/dev-bypass`: non-production web-session development helper.
- `GET /api/auth/web/session`: restores the current web session and returns the user, expiry, and in-memory CSRF token.
- `POST /api/auth/web/logout`: revokes the current web session and clears its cookie.
- `GET /api/auth/me`: returns the current authenticated user.
- `POST /api/auth/mobile/email/verify`: verifies an email code for a mobile installation and returns the opaque access/refresh session envelope.
- `POST /api/auth/mobile/refresh`: rotates a single-use refresh token and returns a replacement session envelope.
- `POST /api/auth/mobile/logout`: revokes the current device session. Accepts the current bearer credential and optional refresh-token body.
- `POST /api/auth/mobile/logout-all`: revokes every mobile device session for the current account.
- `GET /api/auth/mobile/sessions`: lists active device sessions for the current account without returning credentials.
- `DELETE /api/auth/mobile/sessions/:sessionId`: revokes one device session owned by the current account.
- `GET /api/users/me/preferences`: returns authenticated user preferences such as `themeMode` and `taskSubteamIds`.
- `PATCH /api/users/me/preferences`: updates authenticated user preferences. `themeMode` accepts `"light"`, `"dark"`, or `null`; `taskSubteamIds` accepts valid task subteam IDs.

Mobile access credentials expire after one hour. Device sessions expire after 30 days without refresh activity or 90 days absolutely, and successful refresh rotates the refresh token exactly once. Web sessions are revocable and require an allowed Origin plus `X-CSRF-Token` on unsafe cookie-authenticated requests.

## Bootstrap And Dashboards

- `GET /api/dashboard`: platform dashboard summary from the current workspace.
- `GET /api/home`: Slack-style home summary for the current user.
- `GET /api/bootstrap`: selected bootstrap payload for initial frontend hydration.
- `GET /api/metrics`: workflow and delivery metrics.
- `GET /api/roster/insights`: roster participation and contribution insights.

### Audit History Retention — Pre-deployment Requirements

The policy below is not implemented. Snapshot actions currently append indefinitely; there is no scheduled purge, anonymization, review-hold registry, or deletion protection. Establish and test these controls before deployment.

Audit actions are operational history for create, update, and delete activity exposed through
`/api/bootstrap` as `actions`. They support accountability, troubleshooting, and scoped activity
review; they are not a permanent archive of student activity. This policy is designed to align with
FTC COPPA guidance that children's personal information should be retained only as long as needed
and deleted with reasonable safeguards:
https://www.ftc.gov/business-guidance/resources/complying-coppa-frequently-asked-questions

Retention policy:

- Retain audit actions for 3 years after the end of the season in which the action occurred.
- After the retention window, delete the audit action or anonymize actor/member references,
  free-text labels, and messages. Keep only aggregate, non-identifying metrics when needed.
- Treat student audit references as personal data and likely minor data. Audit messages should
  avoid sensitive free text, private notes, unnecessary contact details, photos, or precise
  personal details.
- Honor verified parent/guardian or admin privacy requests through deletion or anonymization
  unless a documented safety, legal, or operational reason requires temporary retention.
- Archive hides a domain record from normal active views but does not shorten audit retention.
- Delete removes the domain record from normal lists while the audit action remains as a minimal
  tombstone until retention expires. Deleted-record audit entries must not require the deleted
  entity to still exist for scoped history display.
- `/api/bootstrap` returns scoped audit actions to authenticated, non-external users alongside the
  rest of the scoped workspace payload. Audit messages therefore must stay minimal and
  non-sensitive. Broad audit browsing is limited to leads, mentors, admins, or other explicitly
  authorized users with a legitimate operational need. Bulk export, retention override, archive,
  and manual deletion tools are admin-only operations for maintenance, privacy requests, incident
  review, and compliance review, not general browsing.
- `GET /api/audit/export`: admin-only audit action export. Supports `format=json|csv`,
  `seasonId`, `projectId`, `entityType`, `from`, and `to` query filters. Date filters use ISO
  datetimes and are inclusive.

### Event pit assistance

GET and POST `/api/milestones/:eventId/pit-assistance` list and sign requests in a robot competition. Active season crew can record a need or offer on behalf of a team. The requester or an event lead selects an offer, explicitly replaces a prior selection, confirms fulfillment or cancels. The offer recorder or lead may withdraw it. Withdrawal of the accepted offer reopens the request and preserves other offers. Every change includes its operation ID and previous signed entry. The ledger records coordination and handoff separately from physical inventory transactions.

## Tutorial Session

- `POST /api/tutorial/session/start`: starts an isolated, in-memory tutorial for the signed-in lead, mentor or administrator.
- `POST /api/tutorial/session/reset`: uses mode `session` to leave the tutorial or `baseline` to restart it.

## Planning

- `GET /api/seasons`: list seasons.
- `POST /api/seasons`: create a season.
- `GET /api/projects`: list projects.
- `POST /api/projects`: create a project.
- `PATCH /api/projects/:projectId`: update a project.
- `GET /api/workstreams`: list workstreams.
- `POST /api/workstreams`: create a workstream.
- `PATCH /api/workstreams/:workstreamId`: update a workstream.
- `GET /api/milestones`: list milestones.
- `POST /api/milestones`: create a milestone.
- `PATCH /api/milestones/:milestoneId`: update a milestone.
- `DELETE /api/milestones/:milestoneId`: delete a milestone.
- `GET /api/tasks/:taskId/milestones`: list milestones matched to a task. Both lookup directions include explicit schedule links and matching requirement targets. Artifacts link through their task references. Part instances use the iteration of their definition. An individual matching target can link a task even when other required targets keep the milestone unready.
- `GET /api/milestones/:milestoneId/tasks`: list tasks matched to a milestone.

## Tasks And Blockers

- `GET /api/tasks`: list tasks, with filters and pagination handled by route helpers.
- `POST /api/tasks` creates a task. Requires mentor, lead, or admin. Supply an optional `operationId` (8–128 characters after trimming) to retry the same payload within one account and workspace. An identical retry returns the current task in `201 { item }` without changing it. Reuse with a different payload or after deletion returns `409`. Omit this field on PATCH. Owners, assignees and mentors must be active in the project season. Roster changes that would invalidate assignments return `409` until you reassign those tasks.
- `POST /api/tasks/:taskId/claim`: claim a task for the signed-in student or lead. Optional `{ "start": true }` starts eligible unblocked work. Returns `409 task_already_claimed` when another owner claimed first.
- `POST /api/tasks/:taskId/release`: release a task. Students can release their own task; leads, mentors, and admins can release any task.
- `POST /api/tasks/:taskId/reassign`: assign or unassign a task owner. Requires lead, mentor, or admin.
- `PATCH /api/tasks/:taskId`: update a task. Requires mentor, lead, or admin. Setting status to `complete` returns `409` until required work-log, documentation and reviewed QA evidence exist, or while blocking risks or unfinished hard dependencies remain.
- `DELETE /api/tasks/:taskId`: delete a task. Requires mentor, lead, or admin.
- Robot tasks require a subsystem, either selected directly or inferred from a mechanism or part. Other project types can omit all three. Workstreams are optional and must belong to the selected project.
- Deleting a task, subsystem, mechanism, part definition or part instance detaches its references from editable records. Direct deletion and cascades return `409` if a reviewed report, test result, finding or design iteration cites a removed target, or a risk uses it as its source. Part updates also return `409` if the resulting placement falls outside a linked task’s targets. Retarget that task first.
- `GET /api/task-targets`: list valid target entities for task linkage.
- `GET /api/task-dependencies` lists dependencies. Project and season filters hide satisfied prerequisites outside the selection while keeping unmet prerequisites visible. Use the unfiltered bootstrap for a complete dependency edit baseline.
- A committed conditional title or summary edit can include `delta` beside `item`. It contains the new audit `action` metadata (without before/after snapshots) and `previousActionId` (null for the first event). Apply the task in place and prepend its action only to a current, matching workspace. Refresh after an audit gap, replay, or missing delta. Other clients can continue reading `item`.
- Edit dependencies through `PATCH /api/tasks/:taskId` with `dependencyEdit: { before, after }`. Both arrays contain all dependencies for that task with `id` and `createdAt` omitted. Order is irrelevant. The server commits field and dependency edits together. An already applied edit succeeds on retry. Stale edits and removal of dependencies linked to risks or evidence return `409`. A condition change on the same target keeps its ID. Missing targets, self-dependencies and hard task cycles return `400`. Remove dependencies on a task, milestone or part instance before deleting its target.

## Work Logs And Meetings

- `POST /api/work-logs`: create a work log. Any internal user may create; the authenticated member is recorded as `createdById` when a matching roster profile exists. For recorded work, a linked member may send a stable `submissionId`. An identical retry returns 200 with `replayed: true` and the current `item`, or `item: null` if it was deleted. Reusing that ID with a different original payload returns 409. The server retains the actor, submission ID, and original payload digest for the lifetime of that workspace snapshot, including after deleting the log. Tutorial workspaces have separate receipts. Bootstrap omits this internal collection.
- `PATCH /api/work-logs/:workLogId`: update a work log. Requires mentor or admin; leads are excluded.
- `DELETE /api/work-logs/:workLogId`: delete a work log. Requires mentor or admin; leads are excluded.
- `GET /api/meetings`: list meeting-focused workflow data.
- `POST /api/meetings`: create a meeting. Requires mentor, lead, or admin. Meeting and milestone timestamps accept ISO local/offset datetimes; create and PATCH validate the complete start/end interval.

### Event retrospectives

GET and POST `/api/event-retrospectives/:projectId` read and sign a project’s change and verification history. A plan cites an actual work log, an observed issue, a responsible member, a later project event and a criterion for verification. A log outside the source event needs an explanation of its relevance. The owner or a lead signs implementation. A subsequent event check records success, recurrence or inconclusive evidence. Linking a packing line freezes its identity and expected quantity. A successful check requires the corresponding actual packed quantity. A signed change of owner or event preserves previous implementation and requires a new sign-off.

## Reports, QA, And Risks

- `GET /api/reports`: list reports.
- `GET/POST /api/student-handoffs/:seasonId` tracks recurring duties in the receiving season. The nominee signs a demonstration. A separate outgoing holder or season lead records the assessment. Transfer preserves the outstanding exception until its new holder or a lead records closure.
- `GET/POST /api/reports/:sourceId/drive-evidence` reads and signs aligned video and Driver Station log markers, drive decisions and later measured practice runs for submitted robot results. A signed decision freezes which practice reports already existed. A check preserves its measurement, setup, unit and report provenance.
- `POST /api/reports`: create a typed report (`qa`, `practice`, `competition`, or `review`) with project ownership and typed `targetRefs`. QA creation accepts `draft` or `submitted`; a QA `status: "reviewed"` request returns 400 with the required transition route. Use this endpoint for nonapproval evidence only.
- `GET /api/report-findings`: list report findings.
- `POST /api/report-findings`: create a report finding only from a mentor/admin reviewed QA report. The corrective task and optional QA risk must belong to that report and overlap its target scope.
- `GET /api/qa-reports`: list QA reports. Legacy reviewed evidence without server approval stamps includes `needsReverification: true` and does not satisfy completion/readiness.
- `POST /api/qa-reports`: create draft or submitted QA evidence using project ownership and typed `targetRefs`; reports may target any supported domain entity. A reviewed status returns 400 and points to the transition route.
- `POST /api/qa-reports/submit`: save QA evidence atomically. A submission may contain multiple part targets, but at most one distinct task target; multiple task targets return 400 before publishing any report or workflow effects. Draft/submitted reports retain their QA request and create no task, risk, or finding. An authenticated, roster-linked mentor or admin can close the active request with a reviewed report. A reviewed pass completes an eligible task. Other reviewed outcomes return a waiting task to work. Standalone reviews must name the active request and cover its targets to close it. The server records reviewer identity, approval time and review order. `createdAt` is observation time.
- `POST /api/report-findings/:findingId/retest`: mentor/admin only, supports both QA and test findings. Payload is `{ operationId?, sourceType?, result: "pass" | "fail", notes, evidenceNotes?, observedAt? }`. `operationId` is optional for older clients; clients that retry should durably preserve and resend the same key and normalized payload. Matching retries return the existing record; a changed payload with the same reviewer/category/finding/key returns 409. `sourceType` is optional unless the same ID exists in both categories, in which case it is required or the route returns 409. The response includes `sourceType`, source ID, reviewer-attributed retest history, frozen instance/revision coverage and server verification order. Passing retest resolves only the finding; it supersedes only its linked historical failure when current revision and instance coverage match. A risk changes only when it was generated from that source, links to the finding's target and corrective task, and is exclusively linked to that finding. Corrective task completion alone does not resolve a finding.
- `POST /api/reports` and `POST /api/qa-reports` accept draft/submitted evidence. A reviewed status is rejected with 400 and directs authors to `POST /api/qa-reports/submit` for the authorized review transition.
- `GET /api/qa-requests`: list QA requests.
- `POST /api/qa-requests`: create a QA request. A task-targeted request requires exactly one in-progress task without blocking risks or unfinished dependencies, an active mentor in its season, and an assigned requester or lead/mentor/admin. The authenticated requester overrides client identity. The command atomically persists the request, task mentor, `waiting-for-qa` status and audit entry; the response contains `{ item, task }`. Retrying a pending task request for the same mentor returns the existing request. Starting a new review cycle creates a new request ID. Taskless requests retain their independent subject/target workflow and return `task: null`.
- `GET /api/test-results`: list test results.
- `POST /api/test-results`: create a test result. Server `createdAt` and `verificationOrder` own ordering; optional `observedAt` preserves the operator's observation date. Caller-supplied order/revision/coverage fields are not authoritative. Legacy results without stamps remain stored, include `needsReverification: true` in list/bootstrap output and do not satisfy readiness.
- `GET /api/risks`: list risks.
- `POST /api/risks`: create a risk, including typed `category: "help"` requests. Optional `createdByMemberId` references a roster member; authenticated requests derive the creator from the session.
- `PATCH /api/risks/:riskId`: update a risk. Creator attribution is immutable.
- `DELETE /api/risks/:riskId`: delete a risk.
- Risk payloads use status `open`, `in-progress`, `blocked`, or `resolved`; new risks default to `open`. `ownerMemberId` and `mitigationDueDate` are nullable. A non-null owner must reference a workspace member, and mitigation due dates use `YYYY-MM-DD`.

## Inventory And Manufacturing

- `GET /api/materials`: list materials.
- `POST /api/materials`: create a material.
- `PATCH /api/materials/:materialId`: update a material.
- `DELETE /api/materials/:materialId`: delete a material unless a purchase, part definition, or manufacturing task references it.
- `GET /api/artifacts`: list artifacts.
- `POST /api/artifacts`: create an artifact.
- `PATCH /api/artifacts/:artifactId`: update an artifact.
- `DELETE /api/artifacts/:artifactId`: delete an artifact.
- `GET /api/manufacturing/processes`: list the process catalog.
- `POST /api/manufacturing/processes`: add a process `{ "code": "laser-cut", "name": "Laser Cut" }`. Requires mentor/admin.
- `PATCH /api/manufacturing/processes/:processId`: archive an unused process with `{ "isActive": false }`. Requires mentor/admin; in-use processes return `409`.
- Manufacturing work is represented by a Robot Kanban Task with `workType=manufacturing`; `manufacturingDetails` holds its technical part, quantity, process, fulfillment source, material/files, tolerances, and QA requirements. It has no separate status or assignment workflow.
- `GET /api/purchases`: list purchase items.
- `POST /api/purchases`: create a requested, unapproved purchase item. Purchases with `kind` other than `manufacturing-service` and a non-null `partDefinitionId` require a positive whole-number quantity, including when a material is also linked. Material-only and manufacturing-service quantities may be fractional; whole-number part orders have no purchase-order maximum.
- `PATCH /api/purchases/:itemId`: edit non-workflow fields while status is `requested`. A changed quantity or changed discrete-part identity must have a positive whole-number quantity. Unchanged legacy quantities remain readable and allow unrelated metadata edits. Unchanged legacy workflow fields are accepted as no-ops.
- `PUT /api/purchases/:itemId/approval`: approve or revoke approval with `{ "approved": boolean }`. Requires mentor or admin and derives approver metadata from the session; approval cannot be revoked after purchasing begins.
- `POST /api/purchases/:itemId/transition`: advance through `not-ordered -> ordered -> shipped -> delivered`, or cancel before delivery. Ordering requires approval. Requires mentor/admin; accepts optional `finalCost: { amount, currency } | null` and `purchaseOrderNumber: string | null`. The current order state is accepted to edit metadata without advancing, and same-state retries preserve transition timestamps.
- `DELETE /api/purchases/:itemId`: delete a purchase item without receipt history. Requires mentor or admin; receipt-bearing purchase history is retained.

Workflow endpoints return `403` for insufficient role, `404` for a missing item, and `409` for a non-adjacent or otherwise invalid transition.

### Physical inventory reconciliation

`GET /api/materials/:materialId/counts` returns the current location, unit, movement and observation anchors, signed history and caller permissions. A roster-linked student, lead, mentor or admin submits the physical shelf quantity and optional note with those anchors to `POST /api/materials/:materialId/counts`. Retrying the same observation as its author returns its record. A new movement or observation requires a fresh count.

A roster-linked mentor or admin can post to `/api/materials/:materialId/counts/:countId/approve`. Approval atomically records the reviewer and posts the absolute shelf quantity as a physical-count ledger entry. Previously unknown stock can therefore be established by an observed count. Prior movements, observations and subsequent receipts remain in history.

## Team And Robot Structure

- `GET /api/responsible-groups`: list canonical team groups.
- `POST /api/responsible-groups`: create a team with a season, applicable project IDs and member IDs. ResponsibleGroups and WorkTypes are independent; creating or renaming a team does not create or change WorkTypes. An empty project list applies to every project in the season. Requires mentor/admin.
- `PATCH /api/responsible-groups/:groupId`: edit team name, season, project applicability, membership, primary student membership, or archive state. Students may belong to multiple teams but have one primary team per season. `primaryMemberIds` must be a subset of `memberIds` and contain only students or student leads. Assigning a student as primary in another team transfers the primary membership. If you omit `primaryMemberIds`, removing or archiving a primary membership falls back to another active team membership when available. Projects must belong to the selected season. Members qualify through their home season or any active season. Changing a member’s role recalculates primary eligibility without removing team membership. Tasks continue to reference groups through `responsibleGroupId`.
- `DELETE /api/responsible-groups/:groupId`: remove a team. Existing tasks remain and have `responsibleGroupId` cleared; typed target references and risk group ownership are also cleared. Affected students transfer primary capacity attribution to another active membership when available. Requires mentor/admin.
- `GET /api/members`: list members.
- `POST /api/members`: create or invite a member. Mentors/leads may create ordinary accounts; only admins may create mentor/admin/elevated accounts.
- `PATCH /api/members/:memberId`: update a member. Role, elevated state, and sign-in email changes require admin; the final admin cannot be demoted.
- `DELETE /api/members/:memberId`: delete a member. Requires admin, and the final admin cannot be deleted. Member commands reject task-invalidating role changes or sole-contributor deletion until tasks are reassigned. Deleting a QA mentor with legal remaining task contributors cancels their active requests and returns the affected waiting tasks to `in-progress` atomically, so another mentor can be requested.
- `POST /api/subsystems`: create a subsystem. Child integration tasks inherit eligible active parent contributors or the authenticated student/lead/mentor creator. Creation fails atomically when no legal task contributor is available.
- `PATCH /api/subsystems/:subsystemId`: update a subsystem.
- `DELETE /api/subsystems/:subsystemId`: delete a subsystem.
- `POST /api/mechanisms`: create a mechanism and its wiring task. Task contributors inherit eligible active subsystem people or the authenticated student/lead/mentor creator; missing legal contributors reject the entire creation.
- `PATCH /api/mechanisms/:mechanismId`: update a mechanism.
- `DELETE /api/mechanisms/:mechanismId`: delete a mechanism.
- `GET /api/part-definitions`: list part definitions.
- `POST /api/part-definitions`: create a part definition. Acquisition is expressed by its default acquisition method; executable work is created as a Task and COTS purchasing as a PurchaseItem.
- `PATCH /api/part-definitions/:partDefinitionId`: update a part definition.
- `DELETE /api/part-definitions/:partDefinitionId`: delete a part definition.
- `GET /api/part-instances`: list part instances.
- `POST /api/part-instances`: create a part instance.
- `PATCH /api/part-instances/:partInstanceId`: update a part instance.
- `DELETE /api/part-instances/:partInstanceId`: delete a part instance.

### Fitted hardware captures

GET `/api/robot-configurations/:subsystemId` returns current installed components, eligible test evidence and signed historical captures. A season roster member can POST a capture for the practice or competition robot using the displayed catalog digest and selected test digests. Copying a capture preserves its fitted references and allows explicitly adding newly installed components. The server rejects stale evidence and identifies retries by actor, operation ID and command contents.

### Robot fault investigations

Read or append cases under `/api/robot-faults/:subsystemId`. An active robot-season roster member signs each entry. An observed symptom records the match or bench session, source reference and time or offset. A component selection retains its label at the time of observation. Interventions record work performed. Follow-up observations distinguish recurrence, failure to reproduce and inconclusive evidence. Closing a case requires a check that did not reproduce the symptom. A subsequent recurrence reopens the same case. A stable operation ID and the previous entry ID protect against duplicate or stale sign-offs.

## Media Uploads

- `POST /api/media/presign-upload`: accepts `{ projectId, fileName, contentType, sizeBytes }` and returns an exact-length presigned image PUT in the project's team bucket.
- `POST /api/media/presign-video-upload`: accepts `{ projectId, fileName, contentType, sizeBytes }` and returns an exact-length presigned video PUT in the project's team bucket.

Media signing enforces kind-specific maximum sizes, a per-IP issuance rate, and an hourly identity/team byte quota. The returned URL signs `Content-Length`; clients must upload the exact byte length declared in `sizeBytes`.

## Iterations And Findings

- `GET /api/iterations`: list design iterations.
- `GET /api/findings`: list findings across reports and tests.

## STEP CAD

- `POST /api/cad/step-imports/debug-parse`: parse a STEP payload and return diagnostics without persisting an import.
- `POST /api/cad/step-imports`: create a STEP import run and CAD snapshot. Supplied project/season IDs must exist and agree; omitted season uses the selected project season.
- `GET /api/cad/import-runs`: list STEP/generic CAD import runs.
- `GET /api/cad/import-runs/:importRunId`: get one import run with snapshot and warnings.
- `GET /api/cad/snapshots`: list CAD snapshots.
- `GET /api/cad/snapshots/:snapshotId`: get snapshot metadata and parser summary counts.
- `GET /api/cad/snapshots/:snapshotId/tree`: get the assembly tree.
- `GET /api/cad/snapshots/:snapshotId/mappings`: get snapshot mapping proposals.
- `GET /api/cad/snapshots/:snapshotId/hierarchy-review`: get hierarchy review data.
- `GET /api/cad/snapshots/:snapshotId/part-match-proposals`: get proposed matches to existing part records.
- `POST /api/cad/snapshots/:snapshotId/hierarchy-review/apply`: apply hierarchy review decisions.
- `POST /api/cad/snapshots/:snapshotId/mappings/apply`: apply mapping review decisions.
- `POST /api/cad/snapshots/:snapshotId/finalize`: finalize a snapshot.
- `GET /api/cad/snapshots/:snapshotId/diff`: compare a snapshot to the previous comparable snapshot.
- `POST /api/cad/mapping-rules`: create a reusable mapping rule.
- `PATCH /api/cad/mapping-rules/:id`: update a mapping rule.

## Onshape

- `GET /api/onshape/overview`: full Onshape runtime overview.
- `GET /api/onshape/document-refs`: list saved document references.
- `POST /api/onshape/document-refs`: parse and save an Onshape document reference.
- `GET /api/onshape/import-estimate`: estimate sync calls and budget fit.
- `GET /api/onshape/budget`: read the local Onshape API budget record.
- `POST /api/onshape/import-runs`: start a link-only, shallow, BOM, or deep-release import.
- `GET /api/onshape/import-runs`: list Onshape import runs.
- `GET /api/onshape/import-runs/:importRunId`: get one Onshape import run with logs, warnings, and snapshots.
- `GET /api/onshape/snapshots`: list Onshape snapshots.
- `GET /api/onshape/cad-tree`: get Onshape assembly nodes.
- `GET /api/onshape/parts`: get Onshape part definitions and instances.
- `GET /api/onshape/warnings`: list Onshape warnings.
- `POST /api/onshape/oauth/authorization-url`: create an OAuth authorization URL.
- `GET /api/onshape/oauth/callback`: receive and exchange an OAuth authorization code.
- `POST /api/onshape/oauth/refresh`: refresh Onshape OAuth credentials.


Dependencies are stored as typed TaskDependency records. Unresolved problems are stored in Risks with typed related targets; Task blocked state and readiness are projections, not duplicate blocker fields.

## Receiving and evidence revisions

`POST /api/purchases/:itemId/receipts` requires a client-generated stable `operationId`, positive finite `quantity` (up to 1,000 per command), and nonempty stock `location`. Reuse the same operation ID and payload when retrying one logical receipt: the original receipt result is returned without applying stock effects again; reuse with a different quantity or location returns `409`. Mentor/admin actors may receive ordered, shipped or delivered purchases; cumulative receipts cannot exceed the purchase quantity, with decimal-safe partial sums. Part-instance receipts require whole-number quantities; material and manufacturing-service receipts allow fractional quantities, and existing fractional purchase quantities remain valid. The returned receipt includes its operation ID, quantity, location, timestamp and created part-instance IDs. Missing receipt history and legacy receipt records without operation IDs remain valid. COTS purchases linked to a part definition create stock instances even when a material reference also exists. Raw-material purchases add material quantity; a conflicting destination for existing material stock is rejected atomically. Outsourced fabrication receipts do not create duplicate stock. Receiving does not complete tasks or verify readiness. Receipt-bearing purchases cannot change their kind, linked task, part or material identity, lower quantity below receipts, or be deleted. Materials referenced by purchases or part definitions cannot be deleted; stock edit permissions remain as before.

QA/test evidence records the applicable part-definition revision. Historical evidence remains stored; evidence without a matching revision cannot verify current readiness. Reviewed QA and the latest result for each test title are considered; failures from different tests remain independent. Generated corrective tasks and risks retain report/finding links. Milestones require meaningful required verification criteria; automatic project `in_scope` markers remain scope metadata and do not establish readiness.

### Pit equipment loans

GET `/api/pit-loans` lists equipment issued to other teams, including partial
returns and donations. POST to the same endpoint with an operation ID, material
ID, positive whole quantity, team number, disposition (loan or donation), and
nullable return date. POST `/api/pit-loans/:loanId/returns` with a new operation
ID and quantity for a partial or full return. Issue and return each publish the
stock movement and loan record in one snapshot commit. Retrying the same
operation with identical quantities returns the existing result.

### Event packing manifests

Competition, practice and demo milestones have an on-demand manifest. Internal
team members can read and update it through `GET` and `PUT` at
`/api/milestones/:milestoneId/packing`. GET returns an item with the milestone
ID, numeric revision and lines. Each line has an ID, container, item name and
whole planned, packed, returned and consumed counts. PUT supplies the last-read
revision and replacement lines. A conflicting edit returns 409. Repeating a
successful write immediately returns its accepted revision. Packed items retain
their identities until the crew explicitly corrects their counts to zero.
Deleting the milestone deletes its manifest. Existing snapshots acquire this
optional collection on the first write.

## Machine qualifications and supervised manufacturing

GET or POST `/api/members/:id/machine-qualifications` to read history or record a demonstration. Every write supplies the machine’s Tools record ID, level, observed evidence, previous sign-off ID (null on the first entry) and retry operation ID. The authenticated mentor/admin reviewer must be roster-linked and distinct from the subject. Historical records capture the participants' names and identifiers.

GET or POST `/api/tasks/:id/machine-pairing` to review or record an in-house task pairing. Supply the machine, assigned operator, optional qualified supervisor, sign-off IDs, previous pairing ID and retry operation ID. The current pairing reports a review issue if its sign-offs or participants change. Previous decisions remain available. Reads require internal access; signatures require an identified reviewer.

## Manufacturing batch traveler

`GET /api/tasks/:taskId/traveler` returns the ordered station balances, finished and scrapped counts, movement history, and the current actor's start/move permissions. An unstarted task returns a null item.

`POST /api/tasks/:taskId/traveler` accepts a start command with quantity, ordered station names in stages, and operationId. The quantity must match the saved in-house manufacturing task. A move command carries operationId, version (number of previously recorded moves), zero-based stage, source (waiting or rework), three whole-piece counts (advance, rework and scrap), and note. Supervisors may start a batch. Supervisors and assigned operators may record moves. A split is atomic. The final station advances to finished. Holding or scrapping requires a note. Identical command retries return the current result. Conflicting retries, stale versions and unavailable quantities return 409.

### Match turnaround

Robot competition milestones expose `GET /api/milestones/:milestoneId/turnaround`
for inspection history, the current member and eligible season crew. POST to the
same path to start a match checklist, sign a check, hand off a defect, record
a repair or verify it. Every action carries a client operation ID. Check actions
also name the expected previous signature. The assigned crew member records the
repair, then a different signed-in crew member verifies it or returns it for
more work. A fresh match starts with unsigned checks. All prior match history
remains available until its milestone is deleted.

### Linear stock cutting

A material inventoried by length has a cut rack at `/api/materials/:materialId/cutting`. GET returns marked pieces, movement and rack anchors, and job history. A roster-linked shop member posts a measured mark, removes a mark with a reason, or records cuts and measured remainders. Registering or untracking a mark does not change the stock ledger. The `/layout` subroute accepts the rack anchor, job, part dimensions and kerf. Lengths are expressed in the material unit. A measured return longer than predicted requires an explanation and cannot exceed source length minus finished parts. Recording a job checks the anchors again and atomically debits just the consumed stock.

## Event spare reservations

Read or change a stock material’s reservations at `/api/materials/:materialId/event-spares`. A roster-linked lead, mentor or administrator can reserve units for a competition, practice or demo through an inclusive UTC date. A reserve request supplies an operation ID, event ID, quantity and expiry. Use or release requests supply the reservation ID, quantity, last operation ID and a new operation ID. Repeating an identical acknowledged operation is safe. Recording use deducts physical inventory in the same write. Release and expiry free stock without adding a receipt. Ordinary stock withdrawals, donations and loans respect active holds. Physical counts can reveal a shortage requiring the affected leads to release or replace stock. The build planner reads current physical and held quantities at `/api/event-spares/stock`.

## Robot battery fleet

GET `/api/battery-fleet/:projectId` reads the team’s packs. POST to the same path records registration, charging, charge confirmation, checkout, return, observation, hold or clearance. Use the pack label printed on the physical battery. Writes require an active roster-linked crew member and an operation ID. Updates include the last history entry’s operation ID as `previousId`. Clearance requires a mentor or administrator. Recording a charge does not clear a hold. Checkout may include a project event ID. The ledger preserves its title even if the event changes later. Observations accept a note and optional measured voltage.

## Machine and mentor appointments

GET or POST `/api/tasks/:taskId/shop-appointments` to review the signed pairing's appointments or book a future interval. Both paired crew members and the machine must be free. An active roster mentor/admin or either paired person may book. Provide the current pairing ID, UTC start/end and an operation ID. Appointments that end exactly when the next begins may share resources. Withdrawal uses the owning task route, appointment ID, reason and a new operation ID. A change in qualification flags an existing appointment for withdrawal and rebooking. A withdrawn appointment retains its original interval, participants, signatures and reason.

## Event scouting imports

GET `/api/milestones/:eventId/scouting` returns an eligible robot competition's received observations, original scouts and uploading crew members. POST to `/prepare` with a new 32-byte random hexadecimal token prepares a sheet for the signed-in, roster-linked scout. The store retains the token digest. POST to `/import` with the downloaded worksheet’s version 1 submission file to record observations. Any active event crew member may deliver the file. Conflicting observations reject the entire import. Identical retries acknowledge the previously recorded entries.

## Grant applications

Active project-season roster members can read and append signed grant records with `GET` and `POST /api/grants/:projectId` for a non-robot project. Mutations carry a grant ID, expected entry count, operation ID and one command (`open`, `screen`, `submit`, `decision` or `report`). Applicants attach a frozen outreach snapshot from the same team and season. Application and report leads or mentors sign submissions. Mentors or admins record funder decisions.

## Scout station coverage

GET `/api/milestones/:eventId/scouting/coverage` lists active event crew, qualification station slots, attributed reports and handoff history. Leads, mentors and administrators may POST a station, inclusive match range, outgoing and incoming scout IDs, previous revision and operation ID. A null incoming scout leaves a gap. Completed reports keep their original observer. Preparing an offline sheet includes current assignments. Later handoffs apply to outstanding matches only.

## Video re-scout review

GET `/api/milestones/:eventId/scouting/reviews` groups original observations by competition, canonical match label and team. POST to the same route to assign a reviewer, submit a video URL and time offset, or sign the decision. Each action checks the latest entry and original-report fingerprint. The event scouting register includes accepted findings separately from the immutable observations and flags previous decisions that need further review.

### Sponsor agreements

Active project-season members can read a non-robot project's sponsor agreements with `GET /api/sponsors/:projectId`. Send a signed command to the same path with `POST`, an agreement ID, operation ID and expected revision. A lead or mentor can record benefits promised by either party, sign completion with evidence, nominate a successor and withdraw a pending nomination. The nominee accepts the handoff. Renewal produces a separate term with outstanding commitments, retaining the original term and signatures.

### Pit interviews

Event scouting exposes `GET` and `POST /api/milestones/:eventId/scouting/pit-visits`. A lead schedules team interviews and evidence-based follow-ups. The assigned event scout records the team's answer or an unsuccessful visit. Follow-up comparisons retain the selected event observation, scout, and reason. Closing records a signed disposition. Each change includes an operation ID, and updates require the previous visit entry.

## External fabrication drawing releases

`GET /api/tasks/:taskId/fabrication-releases` returns the drawing basis, remaining order quantity, purchase receipts available for inspection and signed release history. `POST` accepts `issue`, `acknowledge` and `inspect` commands with an operation ID and the preceding history ID. Issuing freezes the supplier, drawing links and SHA-256 digests, part revision, quantity, process, material and inspection requirements. A superseding issue records how many uninspected pieces the supplier may finish under the preceding drawing. The signed-in team member records the fabricator contact and communication reference. Inspections distinguish accepted and rejected pieces and consume confirmed receipt quantities for linked manufacturing service orders.

## Part revision dispositions

Changing a catalog definition’s revision captures the physical instances in circulation and active manufacturing jobs referencing that exact definition. The review records the previous catalog revision and the location at the time of the change. Prior QA and test evidence stays attached to its original revision. A catalog change alone does not establish which revision is installed.

`GET /api/revision-dispositions/:id` lists affected items, signed history and actor permissions. `POST` takes a decision, work completion or independent verification for one item. A lead may accept the existing item by exception or assign rework or replacement with acceptance criteria. Assigned workers sign completion. A different lead or mentor accepts the work or returns it with evidence.
