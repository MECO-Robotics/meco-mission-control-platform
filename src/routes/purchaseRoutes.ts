import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { createPurchaseItem, getPurchaseItems, receivePurchaseItem, removePurchaseItem, updatePurchaseItem } from "../data/store";
import { validateDiscretePurchaseQuantity, validateReceivedPurchaseItemUpdate } from "../domain/purchaseInvariants";
import { validatePurchaseItemLinks } from "./helpers/linkValidation";
import { filterPurchaseItemsForPerson, paginateItems, readPersonFilter } from "./helpers/paginationFilters";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { purchaseApprovalSchema, purchaseItemPatchSchema, purchaseItemSchema, purchaseReceiptSchema, purchaseTransitionSchema } from "./purchaseSchemas";
import { assessGenericPatch, isNoopPatch, validatePurchaseApproval, validatePurchaseTransition } from "./workflowAuthorization";
import { buildTaskAuditContext, getWorkflowApprovalMember, hasWorkflowApprovalPermission, requireWorkflowApprovalPermission } from "./workflowActors";

function findPurchaseItem(id: string) {
  return getPurchaseItems().find(item => item.id === id);
}

export function registerPurchaseRoutes(
  app: FastifyInstance,
  requireApiSessionIfEnabled: (request: FastifyRequest, reply: FastifyReply) => boolean,
) {
  app.get("/api/purchases", async (request, reply) => {
    if (!requireApiSessionIfEnabled(request, reply)) {
      return;
    }

    const personId = readPersonFilter(request);
    return paginateItems(filterPurchaseItemsForPerson(personId), request.query);
  });

  app.post<{ Body: unknown }>("/api/purchases", { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!requireApiSessionIfEnabled(request, reply)) {
      return;
    }

    const parsed = parseRouteInput(purchaseItemSchema, request.body, reply, "Purchase payload is invalid.");
    if (!parsed) {
      return reply;
    }

    const quantityError = validateDiscretePurchaseQuantity(parsed.data);
    if (quantityError) return reply.code(400).send({ message: quantityError });

    if (
      parsed.data.approvalStatus !== "pending" || parsed.data.approvedById !== null ||
      parsed.data.approvedAt !== null || parsed.data.orderStatus !== "not-ordered" ||
      parsed.data.purchaseOrderNumber !== null || parsed.data.finalCost !== null ||
      parsed.data.orderedAt !== null || parsed.data.deliveredAt !== null
    ) {
      return reply.code(403).send({ message: "Approval and order state must use the purchasing workflow." });
    }

    const validationError = validatePurchaseItemLinks(parsed.data);
    if (validationError) {
      return reply.code(400).send({
        message: validationError,
      });
    }

    const item = createPurchaseItem(parsed.data, buildTaskAuditContext(request));
    return reply.code(201).send({ item });
  });

  app.patch<{ Body: unknown; Params: { itemId: string } }>(
    "/api/purchases/:itemId",
    { config: { snapshotMutation: true } }, async (request, reply) => {
      if (!requireApiSessionIfEnabled(request, reply)) {
        return;
      }

      const parsed = parseRouteInput(
        purchaseItemPatchSchema, request.body, reply,
        "Purchase update payload is invalid.",
      );
      if (!parsed) {
        return reply;
      }

      const currentItem = findPurchaseItem(request.params.itemId);
      if (!currentItem) {
        return reply.code(404).send({
          message: "Purchase item not found.",
        });
      }

      const nextItemShape = { ...currentItem, ...parsed.data };
      const quantityError = validateDiscretePurchaseQuantity(nextItemShape, currentItem);
      if (quantityError) return reply.code(400).send({ message: quantityError });

      const receiptValidationError = validateReceivedPurchaseItemUpdate(currentItem, nextItemShape);
      if (receiptValidationError) {
        return reply.code(409).send({ message: receiptValidationError });
      }

      const policyFailure = assessGenericPatch({
        current: currentItem as unknown as Record<string, unknown>,
        patch: parsed.data as Record<string, unknown>,
        protectedFields: [
          "taskId",
          "kind",
          "approvalStatus",
          "finalCost",
          "approvedById",
          "approvedAt",
          "orderStatus",
          "purchaseOrderNumber",
          "orderedAt",
          "deliveredAt",
        ],
        isApprover: hasWorkflowApprovalPermission(request),
        isPending: currentItem.approvalStatus === "pending" && currentItem.orderStatus === "not-ordered",
        entityLabel: "Purchase item",
      });
      if (policyFailure) {
        return reply.code(policyFailure.statusCode).send({ message: policyFailure.message });
      }
      if (isNoopPatch(
        currentItem as unknown as Record<string, unknown>,
        parsed.data as Record<string, unknown>,
      )) {
        return { item: currentItem };
      }

      const validationError = validatePurchaseItemLinks(nextItemShape);
      if (validationError) {
        return reply.code(400).send({
          message: validationError,
        });
      }

      const item = updatePurchaseItem(request.params.itemId, parsed.data, buildTaskAuditContext(request));

      return { item };
    },
  );

  app.put<{ Body: unknown; Params: { itemId: string } }>(
    "/api/purchases/:itemId/approval",
    { config: { snapshotMutation: true } }, async (request, reply) => {
      if (!requireApiSessionIfEnabled(request, reply)) {
        return;
      }
      if (!requireWorkflowApprovalPermission(
        request,
        reply,
        "Only mentors and admins can approve purchases.",
      )) {
        return;
      }

      const parsed = parseRouteInput(
        purchaseApprovalSchema, request.body, reply,
        "Purchase approval payload is invalid.",
      );
      if (!parsed) {
        return reply;
      }

      const currentItem = findPurchaseItem(request.params.itemId);
      if (!currentItem) {
        return reply.code(404).send({ message: "Purchase item not found." });
      }

      if (currentItem.approvalStatus === parsed.data.approvalStatus) {
        return { item: currentItem };
      }

      const policyFailure = validatePurchaseApproval(currentItem, parsed.data.approvalStatus);
      if (policyFailure) {
        return reply.code(policyFailure.statusCode).send({ message: policyFailure.message });
      }

      const actor = getWorkflowApprovalMember(request);
      if (!actor) {
        return reply.code(403).send({ message: "A mentor or admin roster profile is required." });
      }
      const item = updatePurchaseItem(request.params.itemId, {
        approvalStatus: parsed.data.approvalStatus,
        approvedById: actor.id,
        approvedAt: new Date().toISOString(),
      }, buildTaskAuditContext(request, actor.id));

      return { item };
    },
  );

  app.post<{ Body: unknown; Params: { itemId: string } }>(
    "/api/purchases/:itemId/transition",
    { config: { snapshotMutation: true } }, async (request, reply) => {
      if (!requireApiSessionIfEnabled(request, reply)) {
        return;
      }
      if (!requireWorkflowApprovalPermission(
        request,
        reply,
        "Only mentors and admins can progress purchases.",
      )) {
        return;
      }

      const parsed = parseRouteInput(
        purchaseTransitionSchema, request.body, reply,
        "Purchase transition payload is invalid.",
      );
      if (!parsed) {
        return reply;
      }

      const currentItem = findPurchaseItem(request.params.itemId);
      if (!currentItem) {
        return reply.code(404).send({ message: "Purchase item not found." });
      }

      if (parsed.data.orderStatus === "ordered" && currentItem.approvalStatus !== "approved") {
        return reply.code(409).send({ message: "A purchase must be approved before ordering." });
      }
      const policyFailure = validatePurchaseTransition(currentItem.orderStatus, parsed.data.orderStatus);
      if (policyFailure) {
        return reply.code(policyFailure.statusCode).send({ message: policyFailure.message });
      }

      const actor = getWorkflowApprovalMember(request);
      if (!actor) {
        return reply.code(403).send({ message: "A mentor or admin roster profile is required." });
      }
      const now = new Date().toISOString();
      const item = updatePurchaseItem(request.params.itemId, {
        orderStatus: parsed.data.orderStatus,
        finalCost: parsed.data.finalCost === undefined ? currentItem.finalCost : parsed.data.finalCost,
        purchaseOrderNumber: parsed.data.purchaseOrderNumber === undefined ? currentItem.purchaseOrderNumber : parsed.data.purchaseOrderNumber,
        orderedAt: parsed.data.orderStatus === "ordered" && currentItem.orderStatus !== "ordered" ? now : currentItem.orderedAt,
        deliveredAt: parsed.data.orderStatus === "delivered" && currentItem.orderStatus !== "delivered" ? now : currentItem.deliveredAt,
      }, buildTaskAuditContext(request, actor.id));

      return { item };
    },
  );

  app.post<{ Body: unknown; Params: { itemId: string } }>(
    "/api/purchases/:itemId/receipts", { config: { snapshotMutation: true } }, async (request, reply) => {
      if (!requireApiSessionIfEnabled(request, reply)) return;
      if (!requireWorkflowApprovalPermission(request, reply, "Only mentors and admins can receive purchases.")) return;
      const parsed = parseRouteInput(purchaseReceiptSchema, request.body, reply, "Purchase receipt payload is invalid.");
      if (!parsed) return reply;
      const currentItem = findPurchaseItem(request.params.itemId);
      if (!currentItem) return reply.code(404).send({ message: "Purchase item not found." });
      const result = receivePurchaseItem(request.params.itemId, parsed.data, buildTaskAuditContext(request));
      if ("error" in result) {
        if (result.error === "not-found") return reply.code(404).send({ message: "Purchase item or linked task not found." });
        if (result.error === "over-receipt") return reply.code(409).send({ message: "Receipt quantity exceeds the remaining purchase quantity." });
        if (result.error === "operation-conflict") return reply.code(409).send({ message: "This operationId was already used with a different receipt payload." });
        if (result.error === "not-ordered") return reply.code(409).send({ message: "Only ordered purchases can be received." });
        if (result.error === "location-conflict") return reply.code(409).send({ message: "Material stock already exists at a different location; receive it at the existing stock location." });
        if (result.error === "missing-part-definition") return reply.code(409).send({ message: "The purchased part definition no longer exists." });
        if (result.error === "unknown-purchase-quantity") return reply.code(409).send({ message: "This source purchase has no recorded quantity, so it cannot be received until its quantity is verified." });
        return reply.code(400).send({ message: "Receipt quantity must be positive and finite; part-instance receipts require a whole number." });
      }
      return { item: result.item, receipt: result.receipt };
    },
  );

  app.delete<{ Params: { itemId: string } }>(
    "/api/purchases/:itemId", { config: { snapshotMutation: true } }, async (request, reply) => {
      if (!requireApiSessionIfEnabled(request, reply)) {
        return;
      }

      if (!requireWorkflowApprovalPermission(
        request,
        reply,
        "Only mentors and admins can delete purchases.",
      )) {
        return;
      }

      const item = removePurchaseItem(
        request.params.itemId,
        buildTaskAuditContext(request),
      );
      if (item && "error" in item) return reply.code(409).send({ message: "A purchase with receipt history cannot be deleted." });
      if (!item) {
        return reply.code(404).send({
          message: "Purchase item not found.",
        });
      }

      return { item };
    },
  );
}
