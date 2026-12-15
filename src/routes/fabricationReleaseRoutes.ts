import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { fabricationSheet, getSnapshot, recordFabricationRelease } from "../data/store";
import { fabricationCommand } from "../domain/fabricationRelease";
import { isActiveInSeason } from "../domain/seasonMembership";
import { getTaskActionMember } from "./workflowActors";
import { parseRouteInput } from "./helpers/parseRouteInput";

export function registerFabricationReleaseRoutes(app: FastifyInstance, authorize: (req: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/tasks/:taskId/fabrication-releases";
  type Request = FastifyRequest<{ Params: { taskId: string }; Body: unknown }>;
  function access(req: Request) {
    const snapshot = getSnapshot();
    const task = snapshot.tasks.find(row => row.id === req.params.taskId);
    const season = snapshot.projects.find(row => row.id === task?.projectId)?.seasonId;
    const session = getSessionFromRequest(req);
    const internal = ["student", "lead", "mentor", "admin"];
    const linked = session && internal.includes(session.role) ? getTaskActionMember(req) : null;
    const actor = linked && season && internal.includes(linked.role) && isActiveInSeason(linked, season) ? linked : null;
    const elevated = ["lead", "mentor", "admin"];
    const canIssue = Boolean(actor && session && elevated.includes(actor.role) && elevated.includes(session.role));
    return { actor, canIssue, canRecord: Boolean(actor && task && (canIssue || [task.ownerId, task.mentorId, ...task.assigneeIds].includes(actor.id))) };
  }
  app.get<{ Params: { taskId: string } }>(path, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { canIssue, canRecord } = access(req);
    return { ...fabricationSheet(req.params.taskId), canIssue, canRecord };
  });
  app.post<{ Params: { taskId: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const permissions = access(req);
    const parsed = parseRouteInput(fabricationCommand, req.body, reply, "Invalid fabrication release entry.");
    if (!parsed) return reply;
    if (!permissions.actor || !(parsed.data.kind === "issue" ? permissions.canIssue : permissions.canRecord)) return reply.code(403).send({ message: "This action requires a roster-linked fabrication lead or assigned crew member." });
    return { item: recordFabricationRelease(req.params.taskId, parsed.data, permissions.actor) };
  });
}
