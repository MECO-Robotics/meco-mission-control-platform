import type { FastifyInstance, FastifyRequest, FastifyReply } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { robotFaultSheet, recordRobotFault } from "../data/store";
import { faultCommand, faultState } from "../domain/robotFault";
import { isActiveInSeason } from "../domain/seasonMembership";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerRobotFaultRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/robot-faults/:subsystemId";
  type Params = { subsystemId: string };
  function crew(request: FastifyRequest, seasonId: string) {
    const session = getSessionFromRequest(request);
    const roles = ["student", "lead", "mentor", "admin"];
    const member = session && roles.includes(session.role) ? getTaskActionMember(request) : null;
    return member && roles.includes(member.role) && isActiveInSeason(member, seasonId) ? member : null;
  }
  app.get<{ Params: Params }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const sheet = robotFaultSheet(request.params.subsystemId);
    return { ...sheet, canWrite: Boolean(crew(request, sheet.seasonId)) };
  });
  app.post<{ Params: Params; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const sheet = robotFaultSheet(request.params.subsystemId);
    const actor = crew(request, sheet.seasonId);
    if (!actor) return reply.code(403).send({ message: "Sign in as a team member from this robot season." });
    const parsed = parseRouteInput(faultCommand, request.body, reply, "Invalid fault investigation entry.");
    if (!parsed) return reply;
    const row = recordRobotFault(request.params.subsystemId, parsed.data, actor);
    return { item: { ...row, state: faultState(row) } };
  });
}
