import { getTaskActionMember } from "./workflowActors";
import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getMatchTurnaround, getSnapshot, recordTurnaround } from "../data/store";
import { turnaroundCommand, turnaroundCrew } from "../domain/matchTurnaround";
import { parseRouteInput } from "./helpers/parseRouteInput";

export function registerTurnaroundRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/milestones/:milestoneId/turnaround";
  function actorId(request: FastifyRequest) {
    const user = getSessionFromRequest(request);
    if (!user || !["student", "lead", "mentor", "admin"].includes(user.role)) return null;
    return getTaskActionMember(request)?.id ?? null;
  }
  app.get<{ Params: { milestoneId: string } }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const id = request.params.milestoneId;
    const crew = turnaroundCrew(getSnapshot(), id);
    const member = actorId(request);
    return { item: getMatchTurnaround(id), crew, actorId: crew.some(row => row.id === member) ? member : null };
  });
  app.post<{ Params: { milestoneId: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const member = actorId(request);
    if (!member) return reply.code(403).send({ message: "A roster-linked crew member must sign the inspection." });
    const parsed = parseRouteInput(turnaroundCommand, request.body, reply, "Invalid match inspection.");
    if (!parsed) return reply;
    return { item: recordTurnaround(request.params.milestoneId, parsed.data, member) };
  });
}
