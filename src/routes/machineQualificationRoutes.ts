import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, recordMachinePairing, recordMachineQualification } from "../data/store";
import { pairingCommand, pairingStatus, qualificationCommand } from "../domain/machineQualification";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { isWorkflowApproverRole } from "./workflowAuthorization";

function signedReviewer(request: FastifyRequest) {
  const session = getSessionFromRequest(request);
  if (!session || !isWorkflowApproverRole(session.role)) return null;
  const email = session.email?.trim().toLowerCase();
  return getSnapshot().members.find(row => isWorkflowApproverRole(row.role) && (row.id === session.accountId || Boolean(email && row.email.toLowerCase() === email))) ?? null;
}

export function registerMachineQualificationRoutes(app: FastifyInstance, authorize: (req: FastifyRequest, reply: FastifyReply) => boolean) {
  app.get<{ Params: { id: string } }>("/api/members/:id/machine-qualifications", async (request, reply) => {
    if (!authorize(request, reply)) return;
    const snapshot = getSnapshot();
    const member = snapshot.members.find(item => item.id === request.params.id);
    if (!member) return reply.code(404).send({ message: "Member not found." });
    const actor = signedReviewer(request);
    return { items: (snapshot.machineQualifications ?? []).filter(row => row.memberId === member.id), canSign: Boolean(actor && actor.id !== member.id) };
  });
  app.post<{ Params: { id: string }; Body: unknown }>("/api/members/:id/machine-qualifications", { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const actor = signedReviewer(request);
    if (!actor) return reply.code(403).send({ message: "Sign in as a roster-linked mentor or admin to sign a demonstration." });
    const parsed = parseRouteInput(qualificationCommand, request.body, reply, "Invalid machine demonstration.");
    if (!parsed) return reply;
    return { item: recordMachineQualification(request.params.id, parsed.data, actor) };
  });
  app.get<{ Params: { id: string } }>("/api/tasks/:id/machine-pairing", async (request, reply) => {
    if (!authorize(request, reply)) return;
    const snapshot = getSnapshot();
    const task = snapshot.tasks.find(item => item.id === request.params.id);
    if (!task) return reply.code(404).send({ message: "Task not found." });
    const items = (snapshot.machinePairings ?? []).filter(row => row.taskId === task.id);
    const current = items.at(-1);
    const participants = new Set([task.ownerId, task.mentorId, ...task.assigneeIds]);
    return { items, issue: current ? pairingStatus(snapshot, current) : null, canSign: Boolean(signedReviewer(request)),
      qualifications: (snapshot.machineQualifications ?? []).filter(record => participants.has(record.memberId)) };
  });
  app.post<{ Params: { id: string }; Body: unknown }>("/api/tasks/:id/machine-pairing", { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const actor = signedReviewer(request);
    if (!actor) return reply.code(403).send({ message: "Sign in as a roster-linked mentor or admin to record a pairing." });
    const parsed = parseRouteInput(pairingCommand, request.body, reply, "Invalid machine pairing.");
    if (!parsed) return reply;
    return { item: recordMachinePairing(request.params.id, parsed.data, actor) };
  });
}
