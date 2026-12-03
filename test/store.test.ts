import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

import { createPurchaseItem, createMaterial, createMaterialTransaction, updatePurchaseItem, receivePurchaseItem, getSnapshot, resetStore } from "../src/data/store";

beforeEach(() => {
  resetStore();
});

test("reloading the ledger retains the exact balance after fractional receipts", () => {
  const material = createMaterial({ name: "Fractional stock", category: "hardware", unit: "kg", reorderPoint: null, location: "Shelf", preferredVendorId: null, notes: "" });
  for (const [index, quantity] of [4000, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1].entries()) {
    const result = createMaterialTransaction(material.id, { operationId: `fraction-${index}`, movementType: "receipt", quantity, reason: "Stock received" });
    assert.ok(!("error" in result));
  }
  const readBalance = () => getSnapshot().materials.find(row => row.id === material.id)?.onHandQuantity;
  assert.equal(readBalance(), 4000.6);
  resetStore(getSnapshot());
  assert.equal(readBalance(), 4000.6);
});

test("purchase commands keep receipt history owned by receiving", () => {
  const task = getSnapshot().tasks[0]!;
  const material = createMaterial({ name: "Receipt ownership stock", category: "hardware", unit: "each", reorderPoint: 0, location: "Receiving shelf", preferredVendorId: null, notes: "" });
  const createInput = {
    taskId: task.id, kind: "cots-goods" as const, partDefinitionId: null, materialId: material.id, title: "Receipt ownership test", quantity: 10,
    quotes: [], selectedQuoteId: null, approvalStatus: "approved" as const, approvedById: null, approvedAt: null, purchaseOrderNumber: null,
    orderStatus: "ordered" as const, finalCost: null, expectedDeliveryDate: null, trackingNumber: null, trackingUrl: null, orderedAt: null, deliveredAt: null,
  };
  const beforeCreate = getSnapshot();
  const forgedReceipt = { id: "forged-receipt", quantity: 99, location: "Forged shelf", receivedAt: new Date().toISOString(), partInstanceIds: ["forged-instance"] };
  const created = createPurchaseItem({ ...createInput, receipts: [forgedReceipt] } as unknown as Parameters<typeof createPurchaseItem>[0]);
  assert.deepEqual(created.receipts, []);
  assert.equal(getSnapshot().partInstances.length, beforeCreate.partInstances.length);
  assert.equal(getSnapshot().actions?.length, (beforeCreate.actions?.length ?? 0) + 1);

  assert.ok(!("error" in createMaterialTransaction(material.id, { operationId: "collision-id", movementType: "receipt", quantity: 1, reason: "Separate receipt" })));
  assert.equal(receivePurchaseItem(created.id, { operationId: "collision-id", quantity: 1, location: "Receiving shelf" }).error, "operation-conflict");
  assert.equal(getSnapshot().materials.find((item) => item.id === material.id)?.onHandQuantity, 1);
  const received = receivePurchaseItem(created.id, { operationId: "domain-receipt", quantity: 4, location: "Receiving shelf" });
  assert.ok("receipt" in received);
  assert.equal(getSnapshot().materials.find((item) => item.id === material.id)?.onHandQuantity, 5);
  assert.equal(getSnapshot().materialTransactions.filter((row) => row.purchaseItemId === created.id).length, 1);
  const afterReceive = getSnapshot();
  const copiedPurchaseEntry = createMaterialTransaction(material.id, {
    operationId: "domain-receipt", movementType: "receipt", quantity: 4,
    reason: `Purchase receipt ${created.id}`, taskId: task.id, projectId: task.projectId,
  });
  assert.equal(copiedPurchaseEntry.error, "operation-conflict");
  assert.equal(createMaterialTransaction(material.id, {
    operationId: "negative-consumption", movementType: "consumption", quantity: -1, reason: "Invalid",
  }).error, "invalid-quantity");
  assert.equal(getSnapshot(), afterReceive);

  const beforeReplayActions = afterReceive.actions?.length ?? 0;
  const replay = receivePurchaseItem(created.id, { operationId: "domain-receipt", quantity: 4, location: "Receiving shelf" });
  assert.ok("replayed" in replay && replay.replayed);
  assert.equal(getSnapshot().actions?.length, beforeReplayActions, "idempotent replay does not add stock or audit actions");

  const storedReceipt = getSnapshot().purchaseItems.find((item) => item.id === created.id)!.receipts;
  const beforeUnsafeUpdate = getSnapshot();
  const unsafeReceiptValues = [undefined, [], [{ ...forgedReceipt, id: "replacement-receipt" }]];
  unsafeReceiptValues.forEach((receipts, index) => {
    updatePurchaseItem(created.id, { title: `Legitimate purchase edit ${index + 1}`, receipts } as unknown as Parameters<typeof updatePurchaseItem>[1]);
    assert.deepEqual(getSnapshot().purchaseItems.find((item) => item.id === created.id)!.receipts, storedReceipt);
    assert.deepEqual(getSnapshot().actions?.at(-1)?.changedFields, ["title"]);
  });
  const afterUnsafeUpdate = getSnapshot();
  const updated = afterUnsafeUpdate.purchaseItems.find((item) => item.id === created.id)!;
  assert.equal(updated.title, "Legitimate purchase edit 3");
  assert.deepEqual(updated.receipts, storedReceipt);
  assert.equal(updated.quantity, beforeUnsafeUpdate.purchaseItems.find((item) => item.id === created.id)!.quantity);
  assert.equal(afterUnsafeUpdate.partInstances.length, beforeUnsafeUpdate.partInstances.length);
  assert.deepEqual(afterUnsafeUpdate.partInstances, beforeUnsafeUpdate.partInstances);
  assert.deepEqual(afterUnsafeUpdate.actions?.at(-1)?.changedFields, ["title"]);
});
