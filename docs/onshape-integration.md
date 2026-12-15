# Onshape integration

The Rust backend links an Onshape document to a workspace and saves read-only snapshots. Workspace users with read access can inspect imports. Leads, mentors and admins can create references, manage the connection and run imports. Tutorials cannot contact Onshape.

## Connect an account

1. Configure `ONSHAPE_OAUTH_CLIENT_ID`, `ONSHAPE_OAUTH_CLIENT_SECRET` and `ONSHAPE_OAUTH_REDIRECT_URI` on the API host. Register the same callback URL ending in `/api/onshape/oauth/callback` with Onshape. Use the browser-facing origin so the browser sends its session and state cookies.
2. From a signed-in browser, POST `/api/onshape/oauth/authorization-url` with the CSRF header. Open the returned `authorizationUrl` in the same browser. The state expires in ten minutes and is tied to that account and browser.
3. The GET callback consumes the state and exchanges the code for credentials. GET `/api/onshape/oauth/health` reports the connection state. POST `/api/onshape/oauth/refresh` requests a refresh. The importer also refreshes credentials close to expiry.

The connection is shared by the workspace. Tokens are stored in private SQLite records. Restrict access to the database and backups. Keep client secrets and tokens out of frontend environment variables and logs.

| Optional API host setting | Purpose |
| --- | --- |
| `ONSHAPE_BASE_URL` | Defaults to `https://cad.onshape.com` |
| `ONSHAPE_OAUTH_SCOPES` | Defaults to `OAuth2Read` |
| `ONSHAPE_OAUTH_AUTHORIZATION_URL`, `ONSHAPE_OAUTH_TOKEN_URL` | Override the provider authorization and token URLs |
| `ONSHAPE_OAUTH_ACCESS_TOKEN`, `ONSHAPE_OAUTH_REFRESH_TOKEN`, `ONSHAPE_OAUTH_TOKEN_EXPIRES_AT` | Initial credentials when the database has none |

## Import

POST `/api/onshape/document-refs` with a document `url` and optional `label`, `seasonId`, `projectId`, `subsystemId` or `mechanismId`. Use the returned `item.id` as `documentRefId`. GET `/api/onshape/import-estimate?documentRefId=…&syncLevel=bom` reports the expected calls, cache state and warnings. POST `/api/onshape/import-runs` with `documentRefId` and `syncLevel` to run the import.

| Level | Requests on a cache miss | Result |
| --- | --- | --- |
| `link_only` | None | A recorded job with no snapshot |
| `shallow` | Document metadata | A metadata snapshot |
| `bom` | Document metadata and assembly BOM | Assembly and part records |
| `deep_release` | Fresh metadata and assembly BOM | A local manufacturing release snapshot |

BOM and release imports require an element ID. A release snapshot does not change or approve a release in Onshape. Draft workspace entries expire from the import cache after five minutes. Versions and microversions can reuse saved snapshots indefinitely. A cache hit reuses the snapshot ID and records zero provider calls.

## Inspect results

All paths below use GET under `/api/onshape`.

- `/overview` summarizes the connection, references, runs, jobs and latest snapshot.
- `/document-refs`, `/snapshots`, `/cad-tree` and `/parts` expose references and imported objects.
- `/import-runs`, `/import-runs/{id}`, `/sync-jobs`, `/sync-jobs/{id}`, `/sync-jobs/{id}/issues` and `/warnings` expose import history and diagnostics.
- `/budget` reports local call counts. These counts are advisory and do not include calls from other applications.

See the [import contract](onshape/import-contract.md) for accepted payloads and identity limits. Offline tests cover normalization, permissions and link-only jobs. A real OAuth callback and BOM request require a configured provider account.
