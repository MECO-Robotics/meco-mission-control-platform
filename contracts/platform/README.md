# Platform bootstrap contract

The canonical bootstrap contract for `/api/bootstrap` lives at:

- `contracts/platform/bootstrap/v1/contract.json`

This file is the single source of truth for payload shape across Mission Control clients.
Any change to the endpoint response shape should be represented in this contract file and
propagated to consuming clients via follow-up coordinated PRs in `meco-mission-control-web`
and `meco-mission-control-mobile`.

## Versioning

- `x_contract.contractVersion` inside the JSON schema is a shared contract version.
- Backwards-compatible additions should be released as patch/minor updates to the payload in
  sync with clients.
- Breaking shape changes require a **MAJOR** bump and coordinated client rollout.
- If the contract changes, include migration notes in the PR description and update affected
  client contract validation expectations.

Contract version 2 requires every responsible group to store an `icon` from the
supported team icon enum and a six-digit `#RRGGBB` `color`. Team creation requires
both fields; PATCH omission retains the saved identity. The embedded
`x_commands.responsibleGroup` and `responsibleGroupPatch` describe these inputs.
Identity is explicit and does not follow the team's name or task work types.

Contract version 3 adds a material transaction ledger, tool categorization,
vendor part numbers, and explicit unknown quantities and dates. Update stock
through material transactions rather than editing the derived balance.
Work logs distinguish recorded hours from source evidence and reconstructed
coverage. Only recorded hours contribute to worked time.

Revision 4 types bootstrap rows for seasons, workstreams, members, work logs, attendance, actions, and project-scoped design iterations. Recorded work logs can carry an actor-scoped submission ID for offline retries. The published artifact family stays at v1.

## Validation

The checked-in JSON schema is read directly by Rust. Edit it and the consuming clients together. The published artifact path stays stable. The route inventory in [routes.txt](routes.txt) records the HTTP surface separately from the bootstrap schema. The native test verifies method registration and validates a served tutorial payload and the command definitions.

```sh
cargo test --locked --manifest-path backend/Cargo.toml bootstrap_contract
```

The workspace database also contains private workflow records. See [data and reset instructions](../../README.md#data-and-resets) before changing a local database.

Tasks accept a blank summary on create or edit. The stored field remains a string. This relaxes input validation without changing the bootstrap shape or requiring a reset.
