import { fabricationLots } from "./fabricationRelease";
import { randomUUID } from "node:crypto";
import { z } from "zod";
import type { PartDefinition, SnapshotView } from "./types";

const key = z.string().trim().min(1).max(200);
const reference = z.string().min(1);
const note = z.string().trim().min(1).max(800);
const base = z.object({ operationId: key, changeId: key, targetId: reference, previousId: key.nullable() });
export const dispositionCommand = z.discriminatedUnion("kind", [
  base.extend({ kind: z.literal("decide"), decision: z.enum(["accept", "rework", "replace"]), ownerId: reference.nullable(), rationale: note }).strict(),
  base.extend({ kind: z.literal("complete"), evidence: note }).strict(),
  base.extend({ kind: z.literal("verify"), accepted: z.boolean(), evidence: note }).strict(),
]);
export type DispositionCommand = z.infer<typeof dispositionCommand>;
const target = z.object({
  id: reference, kind: z.enum(["instance", "job"]), label: z.string(), context: z.string(),
  priorEvidence: z.array(z.object({ id: z.string(), kind: z.enum(["QA","Test"]), title: z.string(), result: z.string() }).strict()),
}).strict();
export const revisionRecord = z.object({
  id: key, partId: reference, partNumber: z.string(), fromRevision: z.string(), toRevision: z.string(), at: z.iso.datetime(),
  targets: z.array(target), history: z.array(z.object({
    command: dispositionCommand, actorId: reference, actorName: z.string(), at: z.iso.datetime(), ownerName: z.string().nullable(),
  }).strict()),
}).strict();
export type RevisionChange = z.infer<typeof revisionRecord>;
export function captureRevision(snapshot: SnapshotView, part: PartDefinition, nextRevision: string): RevisionChange | null {
  const targets: RevisionChange["targets"] = [];
  for (const item of snapshot.partInstances) {
    if (item.partDefinitionId !== part.id || ["retired", "lost"].includes(item.location.kind)) continue;
    const location = item.location;
    const context = location.kind === "installed" ? [snapshot.subsystems.find(s => s.id === location.subsystemId)?.name ?? location.subsystemId,
      snapshot.mechanisms.find(m => m.id === location.mechanismId)?.name].filter(Boolean).join(" / ") : "location" in location ? location.location ?? "" : "";
    const evidence = snapshot.qaReports.filter(row => row.targetRevisions?.[part.id] === part.revision && row.inspectedPartInstanceIds?.includes(item.id));
    const tests = snapshot.testResults.filter(row => row.targetRevisions?.[part.id] === part.revision && row.inspectedPartInstanceIds?.includes(item.id));
    targets.push({ id: "instance:" + item.id, kind: "instance", label: item.id, context: [location.kind, context].filter(Boolean).join(" · "),
      priorEvidence: [...evidence.map(row => ({ id: row.id, kind: "QA" as const, title: row.summary || row.id, result: row.result })), ...tests.map(row => ({id: row.id, kind: "Test" as const, title: row.title, result: row.status}))] });
  }
  for (const task of snapshot.tasks) {
    const details = task.manufacturingDetails;
    if (details?.part.kind !== "part-definition" || details.part.partDefinitionId !== part.id) continue;
    const releases = (snapshot.fabricationReleases ?? []).filter(row => row.taskId === task.id);
    const outstanding = fabricationLots(releases).flatMap(lot => {
      const count = lot.allocated - lot.accepted - lot.rejected;
      const release = releases.find(entry => entry.id === lot.id);
      return count > 0 && release?.packet ? [count + " outstanding on released drawing " + release.packet.revision] : [];
    });
    if (!outstanding.length && (task.status === "complete" || !task.batchTraveler && task.status !== "in-progress" && task.status !== "waiting-for-qa" &&
      !snapshot.purchaseItems.some(order => order.taskId === task.id && ["ordered", "shipped", "delivered"].includes(order.orderStatus)))) continue;
    const inScope = (row: { targetRevisions?: Readonly<Record<string, string>>; targetRefs: readonly {kind: string; id: string}[] }) =>
      row.targetRevisions?.[part.id] === part.revision && row.targetRefs.some(ref => ref.kind === "task" && ref.id === task.id);
    const reports = snapshot.qaReports.filter(inScope);
    const tests = snapshot.testResults.filter(inScope);
    targets.push({ id: "job:" + task.id, kind: "job", label: task.title, context: [details.quantity + " pieces", task.status, ...outstanding].join(" · "),
      priorEvidence: [...reports.map(row => ({ id: row.id, kind: "QA" as const, title: row.summary || row.id, result: row.result })), ...tests.map(row => ({ id: row.id, kind: "Test" as const, title: row.title, result: row.status }))] });
  }
  return targets.length ? { id: randomUUID(), partId: part.id, partNumber: part.partNumber, fromRevision: part.revision, toRevision: nextRevision, at: new Date().toISOString(), targets, history: [] } : null;
}

export function dispositionState(history: Readonly<RevisionChange["history"]>, targetId: string) {
  const entries = history.filter(row => row.command.targetId === targetId);
  const last = entries.at(-1);
  const decision = [...entries].reverse().find(row => row.command.kind === "decide");
  const command = last?.command;
  const closed = command?.kind === "decide" && command.decision === "accept" || command?.kind === "verify" && command.accepted;
  const status = !command ? "decision needed" : closed ? "closed" :
    command.kind === "complete" ? "verification due" : "work assigned";
  return { status, previousId: command?.operationId ?? null, ownerId: decision?.command.kind === "decide" ? decision.command.ownerId : null };
}
