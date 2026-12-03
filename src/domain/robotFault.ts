import { z } from "zod";

const key = z.string().regex(/^[\w-]{8,100}$/);
const description = z.string().trim().min(1).max(700);
const evidence = z.object({
  session: z.string().trim().min(1).max(100),
  reference: z.string().trim().min(1).max(250),
  timeReference: z.string().trim().min(1).max(80),
}).strict();
const open = z.object({ kind: z.literal("observe"), operationId: key, symptom: description, evidence,
  componentId: z.string().min(1).nullable() }).strict();
const followup = z.object({ operationId: key, caseId: key, previousEntryId: key });
export const faultCommand = z.discriminatedUnion("kind", [
  open,
  followup.extend({ kind: z.literal("intervene"), work: description, changedComponent: z.string().trim().max(180) }).strict(),
  followup.extend({ kind: z.literal("check"), outcome: z.enum(["symptom-returned", "not-reproduced", "inconclusive"]), evidence, observation: description }).strict(),
  followup.extend({ kind: z.literal("close"), decision: description }).strict(),
]);
export type FaultCommand = z.infer<typeof faultCommand>;
export const faultRecord = z.object({
  id: key, subsystemId: z.string().min(1), projectId: z.string().min(1), entries: z.array(z.object({
    command: faultCommand, actorId: z.string().min(1), actorName: z.string().min(1), at: z.iso.datetime(),
    componentLabel: z.string().nullable(),
  }).strict()).min(1),
}).strict();
export type RobotFault = z.infer<typeof faultRecord>;
export function faultState(record: RobotFault) {
  const last = record.entries.at(-1)!.command;
  if (last.kind === "close") return "closed";
  if (last.kind === "intervene") return "awaiting check";
  if (last.kind === "check") return last.outcome === "symptom-returned" ? "recurred" : last.outcome === "not-reproduced" ? "monitoring" : "inconclusive";
  return "observed";
}
