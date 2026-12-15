import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, recordPitAssistance } from "../data/store";
import { assistanceCommand, assistanceState } from "../domain/pitAssistance";
import { turnaroundCrew } from "../domain/matchTurnaround";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerPitAssistanceRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/milestones/:eventId/pit-assistance";
  type Request = FastifyRequest<{ Params: { eventId: string }; Body: unknown }>;
  function permissions(req: Request) {
    const session = getSessionFromRequest(req);
    const roles = ["student", "lead", "mentor", "admin"];
    const member = session && roles.includes(session.role) ? getTaskActionMember(req) : null;
    const crew = turnaroundCrew(getSnapshot(), req.params.eventId);
    const actor = crew.find(row => row.id === member?.id);
    const leads = ["lead", "mentor", "admin"];
    return { actor, coordinator: Boolean(actor && member && session && leads.includes(member.role) && leads.includes(session.role)) };
  }
  app.get<{ Params: { eventId: string }; Body: unknown }>(path, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, coordinator } = permissions(req);
    const records = (getSnapshot().pitAssistance ?? []).filter(row => row.eventId === req.params.eventId);
    return { actorId: actor?.id ?? null, coordinator, requests: records.map(row => ({ ...row, ...assistanceState(row) })) };
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, coordinator } = permissions(req);
    if (!actor) return reply.code(403).send({ message: "A member of this event season must record pit assistance." });
    const parsed = parseRouteInput(assistanceCommand, req.body, reply, "Invalid pit assistance action.");
    if (!parsed) return reply;
    const row = recordPitAssistance(req.params.eventId, parsed.data, actor, coordinator);
    return { item: { ...row, ...assistanceState(row) } };
  });
}
