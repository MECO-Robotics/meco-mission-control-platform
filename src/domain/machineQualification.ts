import { z } from "zod";
import type { ReadonlyData, SnapshotView } from "./types";
import { isActiveInSeason } from "./seasonMembership";

const id = z.string().trim().min(1).max(150);
const change = { operationId: id, previousId: id.nullable(), machineId: id };
export const qualificationCommand = z.object({ ...change, level: z.enum(["exposure", "supervised", "independent", "revoked"]), evidence: z.string().trim().min(1).max(600) }).strict();
export const pairingCommand = z.object({ ...change, operatorId: id, supervisorId: id.nullable(), operatorSignoff: id, supervisorSignoff: id.nullable() }).strict();
const signature = { id, machineName: z.string(), actorId: id, actorName: z.string(), recordedAt: z.string().datetime() };
export const qualificationRecord = qualificationCommand.extend({ ...signature, memberId: id, memberName: z.string() });
export const pairingRecord = pairingCommand.extend({ ...signature, taskId: id, operatorName: z.string(), supervisorName: z.string().nullable(), operatorSignoff: id, supervisorSignoff: id.nullable() });
export type Qualification = z.infer<typeof qualificationRecord>;
export type Pairing = z.infer<typeof pairingRecord>;

export function qualificationFor(snapshot: SnapshotView, memberId: string, machineId: string) {
  return (snapshot.machineQualifications ?? []).slice().reverse().find(record => record.memberId === memberId && record.machineId === machineId);
}

export function assessPairing(snapshot: SnapshotView, taskId: string, choice: Pick<Pairing, "machineId" | "operatorId" | "supervisorId">) {
  const task = snapshot.tasks.find(row => row.id === taskId);
  const machine = snapshot.materials.find(row => row.id === choice.machineId && row.category === "tool");
  const project = snapshot.projects.find(row => row.id === task?.projectId);
  const operator = snapshot.members.find(row => row.id === choice.operatorId);
  const supervisor = snapshot.members.find(row => row.id === choice.supervisorId);
  const operatorSignoff = qualificationFor(snapshot, choice.operatorId, choice.machineId);
  const supervisorSignoff = choice.supervisorId ? qualificationFor(snapshot, choice.supervisorId, choice.machineId) : null;
  let issue: string | null = null;
  if (!task?.manufacturingDetails || task.manufacturingDetails.fulfillmentSource !== "in-house" || project?.projectType !== "robot") issue = "Choose an in-house robot manufacturing task.";
  else if (!machine) issue = "The machine is unavailable.";
  else if (!operator || ["external", "unknown"].includes(operator.role) || !isActiveInSeason(operator, project.seasonId) || ![task.ownerId, ...task.assigneeIds].includes(operator.id)) issue = "Assign an active operator to the task first.";
  else if (choice.supervisorId && (!supervisor || ["external", "unknown"].includes(supervisor.role) || supervisor.id === operator.id || !isActiveInSeason(supervisor, project.seasonId) ||
    ![task.mentorId, task.ownerId, ...task.assigneeIds].includes(supervisor.id) || supervisorSignoff?.level !== "independent")) issue = "The supervisor must be a distinct, active task participant independently signed off on this machine.";
  else if (!operatorSignoff || !["supervised", "independent"].includes(operatorSignoff.level)) issue = "The operator needs a supervised or independent sign-off for this machine.";
  else if (!choice.supervisorId && operatorSignoff.level !== "independent") issue = "This operator requires a qualified supervisor.";
  return { issue, machine, operator, supervisor, operatorSignoff, supervisorSignoff: supervisorSignoff || null };
}

export function pairingStatus(snapshot: SnapshotView, pairing: ReadonlyData<Pairing>) {
  const current = assessPairing(snapshot, pairing.taskId, pairing);
  return current.issue ?? (current.operatorSignoff?.id !== pairing.operatorSignoff || (current.supervisorSignoff?.id ?? null) !== pairing.supervisorSignoff
    ? "A sign-off changed. Review the pairing before this task uses the machine." : null);
}
