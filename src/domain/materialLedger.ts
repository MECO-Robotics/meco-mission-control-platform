import { toSlug, uniqueId } from "./ids";
import type { Material, MaterialTransaction } from "./types";

export const MAX_MANUAL_MOVEMENT_QUANTITY = 1_000_000;

export interface ManualMaterialMovement {
  operationId: string;
  movementType: "receipt" | "consumption" | "adjustment";
  quantity: number;
  adjustmentDirection?: "increase" | "decrease";
  reason: string;
  taskId?: string;
  projectId?: string;
}

type MovementContext = Pick<MaterialTransaction, "recordedAt" | "actorMemberId">;
type LedgerEntry = Omit<MaterialTransaction, "id" | "materialId" | "quantityDelta"> & { quantityDelta: number };

function roundStock(value: number) {
  return Number(value.toFixed(12));
}

function balanceAfter(balance: number | null, delta: number | null) {
  return balance === null || delta === null ? null : roundStock(balance + delta);
}

export function restoreMaterialBalances(materials: readonly Material[], history: readonly MaterialTransaction[]) {
  const balances = new Map<string, number | null>();
  for (const entry of history) {
    const prior = balances.get(entry.materialId);
    balances.set(entry.materialId, entry.movementType === "physical-count" ? entry.countedQuantity ?? null : balanceAfter(prior === undefined ? 0 : prior, entry.quantityDelta));
  }
  return materials.map(material => {
    const balance = balances.get(material.id);
    return { ...material, onHandQuantity: balance === undefined ? 0 : balance };
  });
}

function existingMovement(history: readonly MaterialTransaction[], materialId: string, operationId: string) {
  return history.find(entry => entry.materialId === materialId && entry.operationId === operationId);
}

function postMovement(material: Material, history: readonly MaterialTransaction[], entry: LedgerEntry, location = material.location) {
  const fallback = entry.purchaseReceiptId ? "receipt" : "movement";
  const id = uniqueId(`material-transaction-${toSlug(entry.operationId) || fallback}`, new Set(history.map(row => row.id)));
  const onHandQuantity = balanceAfter(material.onHandQuantity, entry.quantityDelta);
  return { material: { ...material, onHandQuantity, location }, transaction: { ...entry, id, materialId: material.id } };
}

export function planManualMovement(
  material: Material,
  history: readonly MaterialTransaction[],
  input: ManualMaterialMovement,
  context: MovementContext & { referencesExist: boolean },
) {
  const { movementType, adjustmentDirection } = input;
  const reason = input.reason.trim();
  const decreasesStock = movementType === "consumption" || (movementType === "adjustment" && adjustmentDirection === "decrease");
  const quantity = roundStock(input.quantity);
  if (!Number.isFinite(quantity) || quantity <= 0 || input.quantity > MAX_MANUAL_MOVEMENT_QUANTITY || !reason ||
      (movementType === "adjustment" && adjustmentDirection !== "increase" && adjustmentDirection !== "decrease")) {
    return { error: "invalid-quantity" as const };
  }
  const quantityDelta = decreasesStock ? -quantity : quantity;
  const prior = existingMovement(history, material.id, input.operationId);
  if (prior) {
    const same = !prior.purchaseReceiptId && !prior.purchaseItemId && prior.movementType === movementType &&
      prior.quantityDelta === quantityDelta && prior.reason === reason && prior.taskId === input.taskId && prior.projectId === input.projectId;
    return same ? { material, transaction: prior, replayed: true as const } : { error: "operation-conflict" as const };
  }
  if (material.category === "tool" && movementType === "consumption") return { error: "tools-not-consumable" as const };
  if (!context.referencesExist) return { error: "invalid-reference" as const };
  if (material.onHandQuantity === null && decreasesStock) return { error: "unknown-stock" as const };
  const posted = postMovement(material, history, {
    operationId: input.operationId, movementType, quantityDelta, reason,
    recordedAt: context.recordedAt, actorMemberId: context.actorMemberId,
    ...(input.taskId ? { taskId: input.taskId } : {}), ...(input.projectId ? { projectId: input.projectId } : {}),
  });
  if (posted.material.onHandQuantity !== null && posted.material.onHandQuantity < 0) return { error: "insufficient-stock" as const };
  return { ...posted, replayed: false as const };
}

export function planPurchasedStock(material: Material, history: readonly MaterialTransaction[], receipt: MovementContext & {
  operationId: string; quantity: number; location: string; purchaseItemId: string; purchaseReceiptId: string;
  taskId: string | null; projectId: string;
}) {
  if (existingMovement(history, material.id, receipt.operationId)) return { error: "operation-conflict" as const };
  if (material.onHandQuantity !== null && material.onHandQuantity > 0 && material.location.trim() !== receipt.location) {
    return { error: "location-conflict" as const };
  }
  return postMovement(material, history, {
    operationId: receipt.operationId, movementType: "receipt", quantityDelta: receipt.quantity,
    reason: `Purchase receipt ${receipt.purchaseItemId}`, recordedAt: receipt.recordedAt, actorMemberId: receipt.actorMemberId,
    ...(receipt.taskId ? { taskId: receipt.taskId } : {}), projectId: receipt.projectId,
    purchaseItemId: receipt.purchaseItemId, purchaseReceiptId: receipt.purchaseReceiptId,
    occurredAt: receipt.recordedAt.slice(0, 10), sourceReference: `Purchase item ${receipt.purchaseItemId}, receipt ${receipt.purchaseReceiptId}`,
  }, material.onHandQuantity === 0 ? receipt.location : material.location);
}
