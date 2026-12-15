import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";
import { getSnapshot } from "../../src/data/store";
import { createHash } from "node:crypto";

export async function verifyFabricationHandoff(first: FastifyInstance, second: FastifyInstance, headers: { authorization: string }) {
  const task = getSnapshot().tasks.find(row => row.id === "manufacture-tablet-bracket-cut")!;
  const taskUrl = "/api/tasks/" + task.id, url = taskUrl + "/fabrication-releases";
  const post = (app: FastifyInstance, payload: object) => app.inject({ method: "POST", url, headers, payload });
  const sheet = async () => (await second.inject({ url, headers })).json();
  const artifact = await first.inject({ method: "POST", url: "/api/artifacts", headers, payload: { projectId: task.projectId, kind: "document",
    targetRefs: [{ kind: "task", id: task.id }], title: "Bracket drawing", uri: "https://example.com/bracket.pdf", status: "published" } });
  assert.equal(artifact.statusCode, 201, artifact.body);
  const fileId = artifact.json().item.id;
  async function edit(revision: string, quantity = task.manufacturingDetails!.quantity) {
    const response = await first.inject({ method: "PATCH", url: taskUrl, headers, payload: { manufacturingDetails: { ...task.manufacturingDetails!,
      quantity, fileArtifactIds: [fileId], part: { kind: "provisional", partNumber: "MC-141", revision } } } });
    assert.equal(response.statusCode, 200, response.body);
  }
  await edit("A");
  const basis = await sheet();
  const hashes = { [fileId]: createHash("sha256").update("Revision A sample bytes").digest("hex") };
  const issue = { kind: "issue", recipient: "Sponsor machine shop", instructions: "Make eight brackets", keepUnderPriorRevision: 0,
    operationId: "release-rev-a", previousId: null, basis: basis.basis, fileHashes: hashes };
  for (const invalid of [1.5, 1000001]) {
    await edit("A", invalid);
    const current = await sheet();
    assert.match(current.issue, /whole job quantity/);
    assert.equal((await post(first, { ...issue, basis: current.basis })).statusCode, 409);
    assert.equal((await sheet()).history.length, 0);
  }
  await edit("A");
  const [a,b] = await Promise.all([post(first, issue), post(second, { ...issue, operationId: "competing-release-a" })]);
  assert.deepEqual([a.statusCode,b.statusCode].sort(), [200,409]);
  const firstId = (a.statusCode === 200 ? a : b).json().item.id;
  assert.equal((await post(second, { kind: "inspect", operationId: "unack", previousId: firstId, releaseId: firstId, accepted: 1, rejected: 0, evidence: "Measured", receipt: null })).statusCode, 409);
  const ack = { kind: "acknowledge", operationId: "vendor-confirmed", releaseId: firstId, previousId: firstId, contact: "Sponsor shop lead", communication: "Confirmed via email" };
  assert.equal((await post(first, ack)).statusCode, 200);
  const inspection = { kind: "inspect", operationId: "received-a", releaseId: firstId, previousId: ack.operationId, accepted: 2, rejected: 1, evidence: "One hole out of tolerance", receipt: null };
  assert.equal((await post(second, inspection)).statusCode, 200);
  assert.equal((await post(first, inspection)).statusCode, 200);
  await edit("B");
  const state = await sheet();
  const next = { ...issue, operationId: "release-rev-b", previousId: inspection.operationId, keepUnderPriorRevision: 1, basis: state.basis,
    fileHashes: { [fileId]: createHash("sha256").update("Revision B sample bytes").digest("hex") } };
  assert.equal((await post(first, { ...next, basis: basis.basis })).statusCode, 409);
  const revised = await post(first, next);
  assert.equal(revised.statusCode, 200, revised.body);
  assert.equal(revised.json().item.allocated, 5);
  assert.equal((await post(second, { ...inspection, operationId: "too-many-old", previousId: next.operationId, accepted: 2, rejected: 0 })).statusCode, 409);
  const final = await sheet();
  assert.equal(final.history[0].packet.revision, "A");
  assert.deepEqual(final.history[0].command.fileHashes, hashes);
  assert.equal(final.lots[0].allocated, 4);
  const service = await first.inject({ method: "POST", url: "/api/purchases", headers, payload: {
    taskId: task.id, kind: "manufacturing-service", title: "Sponsor replacement brackets", partDefinitionId: null, materialId: null, quantity: 4,
    quotes: [{ id: "sponsor-offer", vendorId: getSnapshot().vendors[0].id, reference: "RFQ-141", amount: null, quotedAt: null }],
    selectedQuoteId: "sponsor-offer", approvalStatus: "pending", approvedById: null, approvedAt: null, purchaseOrderNumber: null,
    orderStatus: "not-ordered", finalCost: null, expectedDeliveryDate: null, trackingNumber: null, trackingUrl: null, orderedAt: null, deliveredAt: null
  } });
  assert.equal(service.statusCode, 201, service.body);
  const orderId = service.json().item.id;
  const orderUrl = "/api/purchases/" + orderId;
  const approve = await first.inject({ method: "PUT", url: orderUrl + "/approval", headers, payload: { approvalStatus: "approved" } });
  assert.equal(approve.statusCode, 200, approve.body);
  const order = await first.inject({ method: "POST", url: orderUrl + "/transition", headers, payload: { orderStatus: "ordered" } });
  assert.equal(order.statusCode, 200, order.body);
  const ackB = { ...ack, operationId: "ack-B", previousId: next.operationId, releaseId: next.operationId };
  assert.equal((await post(first, ackB)).statusCode, 200);
  const inspectB = { ...inspection, operationId: "inspect-B", previousId: ackB.operationId, releaseId: next.operationId, accepted: 1, rejected: 1 };
  assert.equal((await post(second, inspectB)).statusCode, 409);
  const receive = await second.inject({ method: "POST", url: orderUrl + "/receipts", headers, payload: { operationId: "supplier-return", quantity: 2, location: "QA bench" } });
  assert.equal(receive.statusCode, 200, receive.body);
  const linked = { ...inspectB, receipt: { purchaseId: orderId, receiptId: receive.json().receipt.id } };
  assert.equal((await post(first, linked)).statusCode, 200);
  assert.equal((await post(second, { ...linked, operationId: "reuse-receipt", previousId: linked.operationId })).statusCode, 409);
  assert.equal((await sheet()).receipts[0].available, 0);
}
