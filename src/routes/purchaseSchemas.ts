import { z } from "zod";
import { MAX_RECEIPT_QUANTITY } from "../domain/purchaseInvariants";

export const purchaseItemSchema = z.object({
  taskId: z.string().trim().min(1),
  kind: z.enum(["cots-goods", "manufacturing-service"]),
  title: z.string().trim().min(3),
  partDefinitionId: z.string().trim().min(1).nullable(),
  materialId: z.string().trim().min(1).nullable(),
  quantity: z.coerce.number().min(1),
  quotes: z.array(z.object({ id: z.string().trim().min(1), vendorId: z.string().trim().min(1), reference: z.string().nullable(), amount: z.object({ amount: z.number().nonnegative(), currency: z.string().nullable() }).nullable(), url: z.string().optional(), expiresAt: z.string().nullable().optional(), quotedAt: z.string().nullable() }).strict()),
  selectedQuoteId: z.string().trim().min(1).nullable(),
  approvalStatus: z.enum(["pending", "approved", "rejected"]),
  approvedById: z.string().trim().min(1).nullable(),
  approvedAt: z.string().nullable(),
  purchaseOrderNumber: z.string().nullable(),
  orderStatus: z.enum(["not-ordered", "ordered", "shipped", "delivered", "cancelled"]),
  finalCost: z.object({ amount: z.number().nonnegative(), currency: z.string().nullable() }).nullable(),
  expectedDeliveryDate: z.string().nullable(),
  trackingNumber: z.string().nullable(),
  trackingUrl: z.string().nullable(),
  orderedAt: z.string().nullable(),
  deliveredAt: z.string().nullable(),
}).strict();

export const purchaseItemRecordSchema = purchaseItemSchema.extend({
  taskId: z.string().trim().min(1).nullable(),
  seasonId: z.string().trim().min(1).optional(),
  projectId: z.string().trim().min(1).nullable().optional(),
  sourceStatus: z.string().nullable().optional(),
  sourceReference: z.string().optional(),
  quantity: z.number().min(1).nullable(),
});

export const purchaseItemPatchSchema = purchaseItemSchema.partial();

export const purchaseApprovalSchema = z.object({
  approvalStatus: z.enum(["approved", "rejected"]),
}).strict();

export const purchaseTransitionSchema = z.object({
  orderStatus: purchaseItemSchema.shape.orderStatus,
  purchaseOrderNumber: z.string().trim().min(1).nullable().optional(),
  finalCost: purchaseItemSchema.shape.finalCost.optional(),
}).strict();

export const purchaseReceiptSchema = z.object({
  operationId: z.string().trim().min(1).max(200),
  quantity: z.number().finite().positive().max(MAX_RECEIPT_QUANTITY),
  location: z.string().trim().min(1).max(200),
}).strict();
export const purchaseReceiptRecordSchema = z.object({
  id: z.string(),
  operationId: z.string().min(1).max(200).optional(),
  quantity: z.number().finite().positive().max(MAX_RECEIPT_QUANTITY),
  location: z.string(),
  receivedAt: z.string().nullable(),
  partInstanceIds: z.array(z.string()),
}).strict();
