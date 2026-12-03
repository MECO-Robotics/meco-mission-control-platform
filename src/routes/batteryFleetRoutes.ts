import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { batteryEvents, getSnapshot, recordBattery } from "../data/store";
import { batteryCommand, packState } from "../domain/batteryFleet";
import { isActiveInSeason } from "../domain/seasonMembership";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerBatteryRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/battery-fleet/:projectId";
  function context(request: FastifyRequest<{ Params: { projectId: string } }>) {
    const project = getSnapshot().projects.find(row => row.id === request.params.projectId && row.projectType === "robot");
    if (!project) throw Object.assign(new Error("Choose a robot project to access its team's fleet."), { statusCode: 404 });
    const session = getSessionFromRequest(request);
    const roles = ["student", "lead", "mentor", "admin"];
    const member = session && roles.includes(session.role) ? getTaskActionMember(request) : null;
    const actor = member && roles.includes(member.role) && isActiveInSeason(member, project.seasonId) ? member : null;
    const mentors = ["mentor", "admin"];
    return { project, actor, canClear: Boolean(session && actor && mentors.includes(session.role) && mentors.includes(actor.role)) };
  }
  app.get<{ Params: { projectId: string } }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const { project, actor, canClear } = context(request);
    return { events: batteryEvents(project), packs: (getSnapshot().batteryPacks ?? []).filter(pack => pack.teamId === project.teamId).map(pack => ({ ...pack, ...packState(pack) })), canWrite: Boolean(actor), canClear };
  });
  app.post<{ Params: { projectId: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const { project, actor, canClear } = context(request);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active crew member for this project season." });
    const parsed = parseRouteInput(batteryCommand, request.body, reply, "Invalid battery entry.");
    if (!parsed) return reply;
    recordBattery(project, parsed.data, actor, canClear);
    return { saved: true };
  });
}
