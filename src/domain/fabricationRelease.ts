import { createHash } from "node:crypto";
import { z } from "zod";
import type { ReadonlyData, SnapshotView } from "./types";

const id = z.string().trim().min(1).max(160);
const note = z.string().trim().min(1).max(500);
const count = z.number().int().min(0).max(1000000);
const base = z.object({ operationId: id, previousId: id.nullable() });
const fileHash = z.string().regex(/^[a-f0-9]{64}$/);
const issue = base.extend({ kind: z.literal("issue"), recipient: note, instructions: note, basis: fileHash,
  fileHashes: z.record(id, fileHash), keepUnderPriorRevision: count }).strict();
const ack = base.extend({ kind: z.literal("acknowledge"), releaseId: id, contact: note, communication: note }).strict();
const inspect = base.extend({ kind: z.literal("inspect"), releaseId: id, accepted: count, rejected: count, evidence: note, receipt: z.object({ purchaseId: id, receiptId: id }).strict().nullable() }).strict()
  .refine(input => input.accepted + input.rejected > 0, "Record at least one inspected item.");
export const fabricationCommand = z.discriminatedUnion("kind", [issue, ack, inspect]);
export type FabricationCommand = z.infer<typeof fabricationCommand>;
const frozen = z.object({ taskTitle: z.string(), partNumber: z.string(), revision: z.string(), quantity: count,
  material: z.string(), process: z.string(), tolerances: z.array(z.string()), requirements: z.array(z.string()),
  files: z.array(z.object({ id, title: z.string(), uri: z.string(), updatedAt: z.string() }).strict()) }).strict();
export const releaseEntry = z.object({ id, taskId: id, command: fabricationCommand, actorId: id, actorName: z.string(), at: z.iso.datetime(),
  packet: frozen.nullable(), allocated: count.nullable() }).strict();
export type ReleaseEntry = z.infer<typeof releaseEntry>;

export function drawingBasis(snapshot: SnapshotView, taskId: string) {
  const task = snapshot.tasks.find(row => row.id === taskId);
  if (!task) throw Object.assign(new Error("Task not found."), { statusCode: 404 });
  const details = task.manufacturingDetails;
  if (!details || details.fulfillmentSource !== "outsourced") return { packet: null, basis: "", issue: "Choose a saved outsourced manufacturing task." };
  const ref = details.part;
  const part = ref.kind === "provisional" ? ref : snapshot.partDefinitions.find(row => row.id === ref.partDefinitionId);
  const files = [...new Set(details.fileArtifactIds)].flatMap(id => {
    const file = snapshot.artifacts.find(row => row.id === id && row.projectId === task.projectId);
    return file ? [{ id, title: file.title, uri: file.uri, updatedAt: file.updatedAt }] : [];
  });
  const material = details.material;
  const packet = { taskTitle: task.title, partNumber: part?.partNumber ?? "", revision: part?.revision ?? "", quantity: details.quantity,
    material: material.kind === "specified-material" ? material.name : snapshot.materials.find(row => row.id === material.materialId)?.name ?? "",
    process: snapshot.manufacturingProcesses.find(row => row.id === details.processId)?.name ?? "",
    files, tolerances: [...details.tolerances], requirements: [...details.qaRequirements] };
  const issue = !count.positive().safeParse(packet.quantity).success ? "Set a whole job quantity from 1 to 1,000,000 before releasing pieces." :
    !packet.partNumber.trim() || !packet.revision.trim() ? "Save a part number and drawing revision first." :
    !files.length || files.length !== new Set(details.fileArtifactIds).size || files.some(file => !/^https?:\/\//i.test(file.uri)) ? "Link each fabrication drawing to a shareable project document before issue." : null;
  return { packet, basis: createHash("sha256").update(JSON.stringify(packet)).digest("hex"), issue };
}

export function fabricationLots(entries: readonly ReadonlyData<ReleaseEntry>[]) {
  const lots = new Map<string, { id: string; allocated: number; accepted: number; rejected: number; acknowledged: boolean }>();
  let current: string | undefined;
  for (const entry of entries) {
    const cmd = entry.command;
    if (cmd.kind === "issue") {
      const prior = current ? lots.get(current) : undefined;
      if (prior) prior.allocated = prior.accepted + prior.rejected + cmd.keepUnderPriorRevision;
      lots.set(entry.id, { id: entry.id, allocated: entry.allocated!, accepted: 0, rejected: 0, acknowledged: false });
      current = entry.id;
    } else {
      const lot = lots.get(cmd.releaseId)!;
      if (cmd.kind === "acknowledge") lot.acknowledged = true;
      else { lot.accepted += cmd.accepted; lot.rejected += cmd.rejected; }
    }
  }
  return [...lots.values()];
}
