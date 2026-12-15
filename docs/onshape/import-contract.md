# Onshape import contract

The importer in `backend/src/cad/onshape.rs` reads HTTPS links from Onshape hosts. Use the path `/documents/{documentId}/{mode}/{referenceId}/e/{elementId}`. The modes are `w` for a mutable workspace, `v` for a version and `m` for a microversion. The element is optional for links and document metadata. Query parameters do not identify an assembly.

## Inputs

The backend fetches document metadata and, for BOM imports, the referenced assembly BOM. It accepts `rootAssembly`, `bomTable` or a top-level object containing `children`, `instances`, `items` or `rows`. Native flat instances can use `parentId` to reference an assembly even when that parent appears later in the response. Cyclic parent chains and duplicate IDs in a flat hierarchy fail validation.

Rows may supply fields directly or in `properties`, `values`, `cells`, `otherProperties`, `itemSource`, `partSource` or `source`. Wrapped cells can supply `value`, `displayValue` or `computedValue`. Quantity defaults to one. The importer limits depth to 40 and bounds expanded record counts and path lengths.

## Stored objects

| Object | Relationship |
| --- | --- |
| Document reference | Stores the original URL, parsed identifiers and optional planning context |
| Import run and sync job | Record the requester, time, outcome, warnings and locally counted requests |
| Snapshot | Points to a reference and its previous snapshot when present |
| Assembly node | Represents the root or a subassembly with its parent and instance path |
| Part definition | Groups matching document, element, revision, part identity and configuration within one snapshot |
| Part instance | Retains its parent, definition, quantity and available transform or suppression data |

Database IDs are local to each import. If the provider omits part IDs, the importer falls back to other row identifiers or names. Identical names without source identifiers can merge. Inspect repeated or ambiguous rows before using quantities for purchasing.

A failed provider request or unsupported payload records a failed run and job without replacing the last valid snapshot. Raw credentials are excluded from diagnostics. The importer does not modify planning data or write back to Onshape.

See [connection and sync instructions](../onshape-integration.md) for configuration, permissions and caching.
