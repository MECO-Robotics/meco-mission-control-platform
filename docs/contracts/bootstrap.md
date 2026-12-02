---
title: Bootstrap API Contract
---

## Canonical contract source

- Source of truth: `src/contracts/bootstrap.ts` in this repository.
- Generated contract artifact: `contracts/platform/bootstrap/v1/contract.json`.
- Runtime validation entrypoint: `GET /api/bootstrap` in `src/routes/registerRoutes.ts` validates
  the response against `bootstrapPayloadSchema`.

## Versioning

- Contract version is tracked by `BOOTSTRAP_CONTRACT_VERSION` in `src/contracts/bootstrap.ts`.
- The numeric payload revision is recorded in `x_contract.contractVersion` and in the published manifest’s `contractVersion`. The directory and tag prefix `v1` identify the artifact family, recorded as `artifactFamily`.
- This undeployed prototype replaces contracts in coordination with both clients.
  Regenerate the artifact with `npm run contracts:generate`, update copied artifacts
  in web and mobile, and run `npm run verify` in each touched repository. No legacy
  payload support or parallel contract version is required for prototype changes.
  Establish a versioning and compatibility policy before serving real clients.

## CI / drift gates

- Platform:
  - `npm run verify` now includes `npm run contracts:verify`.
  - `npm run contracts:generate` writes `contracts/platform/bootstrap/v1/contract.json`.
  - Pushes to protected `development` and `main` publish an attested GHCR artifact at
    `ghcr.io/meco-robotics/meco-bootstrap-contract`. Each channel has a moving `v1-<channel>` tag and an
    immutable `v1-<channel>-sha-<commit>` tag that must resolve to the same digest.
- Web + Mobile:
  - `npm run verify` validates that their copied contract artifact matches the platform source (local checkout or
    GitHub raw URL when available).
  - The web trusted merge gate pulls the public channel artifact, verifies its platform workflow attestation and
    protected-branch source revision, then compares its exact contract bytes before publishing `merge-requirements`.

The GHCR package must remain publicly readable. Public visibility exposes only the generated API schema and its
manifest; no source secrets or credentials are included in the image.

## Migration notes

- Bootstrap includes project-scoped design iterations, their findings and typed target references.
- PM object records in `subsystems`, `mechanisms`, `partDefinitions`, and `partInstances` must include
  `cadSource`, `cadImportSource`, and `cadEditedAfterImport`. `cadSource` is the client-facing normalized bucket
  (`manual`, `step`, or `onshape`), while `cadImportSource` preserves the backend import source enum
  (`MANUAL`, `STEP_UPLOAD`, `ONSHAPE_API`, `ONSHAPE_BOM_CSV`, or `MANUAL_BOM_CSV`). Legacy PM records are
  normalized to manual unless the part definition source text identifies STEP or Onshape provenance.
- Note: PR checks in this repository require `development`-targeted PRs with all required checks passing before merge.

Navigation favorites have been removed. The bootstrap payload has no `favoriteViews`
field, and `/api/navigation/favorites/:viewId` no longer exists. Previously saved
favorites are discarded; no business-data reset or reseed is needed. Old local
snapshot files may retain unused preference bytes until manually removed.
