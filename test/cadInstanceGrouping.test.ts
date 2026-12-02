import assert from "node:assert/strict";
import { test } from "node:test";

import { groupPartInstances } from "../src/cad/cadInstanceGrouping";
import type { CadPartDefinition, CadPartInstance } from "../src/cad/cadTypes";

function instance(id: string, parentAssemblyNodeId: string, instancePath: string, partDefinitionId = "rivet"): CadPartInstance {
  return {
    id,
    snapshotId: "snapshot",
    sourceId: id,
    partDefinitionId,
    parentAssemblyNodeId,
    instancePath,
    quantity: 1,
    stableSignature: `instance:${id}`,
    metadataJson: {},
    createdAt: "2026-01-01T00:00:00.000Z",
  };
}

const rivet: CadPartDefinition = {
  id: "rivet",
  snapshotId: "snapshot",
  sourceId: "rivet-source",
  name: "Rivet",
  normalizedName: "rivet",
  partNumber: null,
  material: null,
  stableSignature: "definition:rivet",
  metadataJson: {},
  createdAt: "2026-01-01T00:00:00.000Z",
};

test("groups identical parts only under the same immediate assembly occurrence", () => {
  const groups = groupPartInstances({
    instances: [
      instance("r1", "intake-left", "/Robot/Intake <1>/Rivet <1>"),
      instance("r2", "intake-left", "/Robot/Intake <1>/Rivet <2>"),
      instance("r3", "intake-right", "/Robot/Intake <2>/Rivet <1>"),
      instance("r4", "roller", "/Robot/Intake <1>/Roller <1>/Rivet <1>"),
    ],
    definitionsById: new Map([[rivet.id, rivet]]),
  });

  assert.deepEqual(groups.map((group) => group.instanceIds), [["r1", "r2"], ["r3"], ["r4"]]);
  assert.equal(groups[0]?.quantity, 2);
});

test("keeps same-named instances separate when part identity is unknown", () => {
  const groups = groupPartInstances({
    instances: [
      instance("unknown-1", "intake", "/Robot/Intake/Rivet <1>", "missing"),
      instance("unknown-2", "intake", "/Robot/Intake/Rivet <2>", "missing"),
    ],
    definitionsById: new Map(),
  });

  assert.deepEqual(groups.map((group) => group.instanceIds), [["unknown-1"], ["unknown-2"]]);
});
