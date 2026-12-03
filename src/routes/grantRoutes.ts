import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { readGrantDesk, updateGrant } from "../data/store";
import { grantRequest } from "../domain/grantApplications";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";
import { isWorkflowApproverRole } from "./workflowAuthorization";

function grantAccess(request: FastifyRequest, projectId: string) {
  const session = getSessionFromRequest(request);
  const member = session && getTaskActionMember(request);
  const roles = ["student", "lead", "mentor", "admin"];
  const desk = readGrantDesk(projectId);
  const actor = member && desk.members.some(m => m.id === member.id) && roles.includes(member.role) && roles.includes(session.role) ? member.id : null;
  return { desk, actor, canDecide: Boolean(actor && isWorkflowApproverRole(session?.role) && isWorkflowApproverRole(member?.role)) };
}

export function registerGrantRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/grants/:projectId";
  type Params = { projectId: string };
  app.get<{ Params: Params }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const { desk, actor, canDecide } = grantAccess(request, request.params.projectId);
    if (!actor) return reply.code(403).send({ message: "Sign in as a roster member to access grant records." });
    return { item: { ...desk, actor, canDecide } };
  });
  app.post<{ Params: Params; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const { actor, canDecide } = grantAccess(request, request.params.projectId);
    if (!actor) return reply.code(403).send({ message: "A signed-in roster member must record grant activity." });
    const parsed = parseRouteInput(grantRequest, request.body, reply, "Check the grant application fields.");
    if (parsed) return { item: { ...updateGrant(request.params.projectId, parsed.data, actor, canDecide), actor, canDecide } };
  });
}
