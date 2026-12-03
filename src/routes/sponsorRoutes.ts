import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { readSponsorDesk, updateSponsorDesk } from "../data/store";
import { canSignSponsorAgreement, sponsorRequest } from "../domain/sponsorAgreement";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";
import { isWorkflowApproverRole } from "./workflowAuthorization";

function signer(request: FastifyRequest, reply: FastifyReply) {
  const session = getSessionFromRequest(request);
  const member = session && getTaskActionMember(request);
  if (!member || !canSignSponsorAgreement(member.role) || !canSignSponsorAgreement(session.role)) {
    reply.code(403).send({ message: "Sign in with a project-season roster account to use sponsor agreements." });
    return;
  }
  return { id: member.id, mentor: isWorkflowApproverRole(member.role) && isWorkflowApproverRole(session.role) };
}
export function registerSponsorRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/sponsors/:projectId";
  type Params = { projectId: string };
  app.get<{ Params: Params }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const actor = signer(request, reply);
    if (actor) return { item: { ...readSponsorDesk(request.params.projectId, actor.id), mentor: actor.mentor } };
  });
  app.post<{ Params: Params; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const actor = signer(request, reply);
    if (!actor) return;
    const input = parseRouteInput(sponsorRequest, request.body, reply, "Check the sponsor agreement fields.");
    if (input) return { item: { ...updateSponsorDesk(request.params.projectId, input.data, actor.id, actor.mentor), mentor: actor.mentor } };
  });
}
