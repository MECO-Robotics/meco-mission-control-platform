import assert from "node:assert/strict";
import { test } from "node:test";

import { MATERIAL_CATEGORIES } from "../src/domain/materialCategories";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("material routes record idempotent stock movements and reject direct balance edits", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const bootstrap = await app.inject({ method: "GET", url: "/api/bootstrap" });
    assert.equal(bootstrap.statusCode, 200, bootstrap.body);
    const material = bootstrap.json().materials.find((item: { onHandQuantity: number | null }) => item.onHandQuantity !== null && item.onHandQuantity > 2);
    assert.ok(material);
    const initialQuantity = material.onHandQuantity as number;
    const initialTransactionCount = bootstrap.json().materialTransactions.filter((item: { materialId: string }) => item.materialId === material.id).length;

    const receipt = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-receipt", movementType: "receipt", quantity: 5, reason: "Restocked" },
    });
    assert.equal(receipt.statusCode, 201, receipt.body);
    assert.equal(receipt.json().item.onHandQuantity, initialQuantity + 5);
    assert.equal(receipt.json().transaction.actorMemberId, "ava");

    resetLimits();
    const forgedActor = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-forged-actor", movementType: "receipt", quantity: 1, reason: "Spoof attempt", actorMemberId: "member-forged" },
    });
    assert.equal(forgedActor.statusCode, 400);

    resetLimits();
    const insufficient = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-too-much", movementType: "consumption", quantity: initialQuantity + 6, reason: "Rejected consumption" },
    });
    assert.equal(insufficient.statusCode, 409);

    resetLimits();
    const consumption = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-consumption", movementType: "consumption", quantity: 2, reason: "Build use" },
    });
    assert.equal(consumption.statusCode, 201, consumption.body);
    assert.equal(consumption.json().item.onHandQuantity, initialQuantity + 3);

    resetLimits();
    const reclassify = await app.inject({ method: "PATCH", url: `/api/materials/${material.id}`, payload: { category: "tool" } });
    assert.equal(reclassify.statusCode, 200, reclassify.body);
    const replay = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-consumption", movementType: "consumption", quantity: 2, reason: "Build use" },
    });
    assert.equal(replay.statusCode, 200, replay.body);
    assert.equal(replay.json().replayed, true);
    const newConsumption = await app.inject({ method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "new-tool-consumption", movementType: "consumption", quantity: 2, reason: "Build use" } });
    assert.equal(newConsumption.statusCode, 400);

    resetLimits();
    const directEdit = await app.inject({ method: "PATCH", url: `/api/materials/${material.id}`, payload: { onHandQuantity: 99 } });
    assert.equal(directEdit.statusCode, 400);

    resetLimits();
    const history = await app.inject({ method: "GET", url: `/api/materials/${material.id}/transactions` });
    assert.equal(history.statusCode, 200, history.body);
    assert.equal(history.json().items.length, initialTransactionCount + 2);
    const latest = await app.inject({ method: "GET", url: "/api/bootstrap" });
    assert.equal(latest.json().materials.find((item: { id: string }) => item.id === material.id).onHandQuantity, initialQuantity + 3);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});

test("material editors can leave photos empty, retain them on unrelated edits, and clear them", async () => {
  await withIntegrationApp(async ({ app }) => {
    const created = await app.inject({
      method: "POST", url: "/api/materials",
      payload: { name: "Audit wire", category: "consumable", unit: "ft", reorderPoint: 0.5, location: "Shelf A", preferredVendorId: null, photoUrl: "" },
    });
    assert.equal(created.statusCode, 201, created.body);
    assert.equal(Object.hasOwn(created.json().item, "photoUrl"), false);
    const url = `/api/materials/${created.json().item.id}`;
    const photoUrl = "https://example.org/wire.jpg";
    const patch = (payload: object) => app.inject({ method: "PATCH", url, payload });
    const set = await patch({ photoUrl });
    assert.equal(set.statusCode, 200, set.body);
    assert.equal((await patch({ location: "Shelf B" })).json().item.photoUrl, photoUrl);
    assert.equal((await patch({ photoUrl: "invalid" })).statusCode, 400);
    const cleared = await patch({ photoUrl: "" });
    assert.equal(cleared.statusCode, 200, cleared.body);
    assert.equal(Object.hasOwn(cleared.json().item, "photoUrl"), false);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});

test("material creation, reclassification, and bootstrap support the category vocabulary", async () => {
  await withIntegrationApp(async ({ app }) => {
    const payload = { name: "Catalog item", unit: "each", reorderPoint: null, location: "Shelf A", preferredVendorId: null };
    const expected = new Map<string, string>();
    for (const [index, category] of MATERIAL_CATEGORIES.entries()) {
      const created = await app.inject({ method: "POST", url: "/api/materials", payload: { ...payload, category } });
      assert.equal(created.statusCode, 201, created.body);
      const { id, category: stored } = created.json().item;
      assert.equal(stored, category);
      const next = MATERIAL_CATEGORIES[(index + 1) % MATERIAL_CATEGORIES.length];
      const updated = await app.inject({ method: "PATCH", url: `/api/materials/${id}`, payload: { category: next } });
      assert.equal(updated.statusCode, 200, updated.body);
      assert.equal(updated.json().item.category, next);
      expected.set(id, next);
    }

    const invalid = "unrecognized-category";
    const invalidCreate = await app.inject({ method: "POST", url: "/api/materials", payload: { ...payload, category: invalid } });
    assert.equal(invalidCreate.statusCode, 400, invalidCreate.body);
    const [firstId] = expected.keys();
    const invalidPatch = await app.inject({ method: "PATCH", url: `/api/materials/${firstId}`, payload: { category: invalid } });
    assert.equal(invalidPatch.statusCode, 400, invalidPatch.body);
    const result = await app.inject({ method: "GET", url: "/api/bootstrap" });
    assert.equal(result.statusCode, 200, result.body);
    const materials: { id: string; category: string }[] = result.json().materials;
    for (const [id, category] of expected) assert.equal(materials.find(item => item.id === id)?.category, category);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
