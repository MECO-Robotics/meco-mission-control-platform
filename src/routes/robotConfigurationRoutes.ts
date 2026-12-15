import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getRobotConfigurations, saveRobotConfiguration } from "../data/store";
import { captureConfiguration } from "../domain/robotConfiguration";
import { isActiveInSeason } from "../domain/seasonMembership";
import { getTaskActionMember } from "./workflowActors";
import { parseRouteInput } from "./helpers/parseRouteInput";

export function registerRobotConfigurationRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/robot-configurations/:subsystemId";
  type Params = { subsystemId: string };
  function actor(request: FastifyRequest, seasonId: string) {
    const session = getSessionFromRequest(request);
    const roles = ["student", "lead", "mentor", "admin"];
    const member = session && roles.includes(session.role) ? getTaskActionMember(request) : null;
    return member && roles.includes(member.role) && isActiveInSeason(member, seasonId) ? member : null;
  }
  app.get<{ Params: Params }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const sheet = getRobotConfigurations(request.params.subsystemId);
    return { ...sheet, canCapture: Boolean(actor(request, sheet.seasonId)) };
  });
  app.post<{ Params: Params; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const sheet = getRobotConfigurations(request.params.subsystemId);
    const member = actor(request, sheet.seasonId);
    if (!member) return reply.code(403).send({ message: "A roster member for this robot season must capture its fitted configuration." });
    const parsed = parseRouteInput(captureConfiguration, request.body, reply, "Invalid fitted configuration.");
    if (!parsed) return reply;
    return { item: saveRobotConfiguration(request.params.subsystemId, parsed.data, member) };
  });
}
