import { z } from "zod";
import { pairingStatus } from "./machineQualification";
import type { ReadonlyData, SnapshotView } from "./types";

const id = z.string().trim().min(1).max(150);
const instant = z.iso.datetime();
const book = z.object({ kind: z.literal("book"), operationId: id, pairingId: id, start: instant, end: instant }).strict();
const withdraw = z.object({ kind: z.literal("withdraw"), operationId: id, appointmentId: id, reason: z.string().trim().min(1).max(300) }).strict();
export const shopCommand = z.discriminatedUnion("kind", [book, withdraw]);
export type ShopCommand = z.infer<typeof shopCommand>;
const actor = { actorId: id, actorName: z.string(), at: instant };
export const appointmentRecord = z.object({
  id, taskId: id, taskTitle: z.string(), machineId: id, machineName: z.string(), operatorId: id, operatorName: z.string(),
  mentorId: id, mentorName: z.string(), booked: book, ...actor, withdrawal: withdraw.extend(actor).nullable(),
}).strict();
export type Appointment = z.infer<typeof appointmentRecord>;

export function appointmentPairing(snapshot: SnapshotView, taskId: string) {
  const pairing = (snapshot.machinePairings ?? []).filter(row => row.taskId === taskId).at(-1);
  if (!pairing) return { pairing: null, issue: "Record a machine operator pairing with an independently qualified mentor first." };
  const task = snapshot.tasks.find(row => row.id === taskId);
  const status = task?.status === "complete" ? "This task is complete." : pairingStatus(snapshot, pairing);
  const mentor = snapshot.members.find(row => row.id === pairing.supervisorId);
  const issue = status ?? (!mentor || !["mentor", "admin"].includes(mentor.role) ? "Pair this operator with a roster mentor independently qualified on this machine." : null);
  return { pairing, issue };
}

export function sharesShopResource(slot: ReadonlyData<Appointment>, machineId: string, people: readonly string[]) {
  return slot.machineId === machineId || people.includes(slot.operatorId) || people.includes(slot.mentorId);
}
