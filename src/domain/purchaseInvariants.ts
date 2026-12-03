import type { PurchaseItem, PurchaseReceipt } from "./types";

export const MAX_RECEIPT_QUANTITY = 1000;

type PurchaseQuantity = Pick<PurchaseItem, "kind" | "partDefinitionId" | "quantity">;

export function validateDiscretePurchaseQuantity(item: PurchaseQuantity, previous?: PurchaseQuantity) {
  if (previous && item.kind === previous.kind && item.partDefinitionId === previous.partDefinitionId &&
      item.quantity === previous.quantity) return null;
  if (item.kind !== "manufacturing-service" && item.partDefinitionId !== null &&
      (item.quantity === null || !Number.isSafeInteger(item.quantity) || item.quantity <= 0)) {
    return "Discrete part purchase quantity must be a positive whole number.";
  }
  return null;
}

type PurchaseReceiptInvariantState = Pick<PurchaseItem, "taskId" | "kind" | "partDefinitionId" | "materialId" | "quantity"> & {
  receipts?: readonly Pick<PurchaseReceipt, "quantity">[];
};

export function validateReceivedPurchaseItemUpdate(previousItem: PurchaseReceiptInvariantState, updatedItem: PurchaseReceiptInvariantState) {
  const receipts = previousItem.receipts ?? [];
  if (receipts.length === 0) return null;

  const receivedQuantity = Number(receipts.reduce((total, receipt) => total + receipt.quantity, 0).toFixed(12));
  const floatingPointTolerance = typeof updatedItem.quantity === "number" && Number.isFinite(updatedItem.quantity)
    ? Number.EPSILON * Math.max(1, Math.abs(updatedItem.quantity), Math.abs(receivedQuantity)) * 8
    : 0;
  if (typeof updatedItem.quantity !== "number" || !Number.isFinite(updatedItem.quantity) ||
      receivedQuantity - updatedItem.quantity > floatingPointTolerance) {
    return "Purchase quantity cannot be lower than the quantity already received.";
  }
  if (updatedItem.taskId !== previousItem.taskId || updatedItem.kind !== previousItem.kind ||
      updatedItem.partDefinitionId !== previousItem.partDefinitionId || updatedItem.materialId !== previousItem.materialId) {
    return "Purchase identity cannot change after receipts have been recorded.";
  }
  return null;
}
