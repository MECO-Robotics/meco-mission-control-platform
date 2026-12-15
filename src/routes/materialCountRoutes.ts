import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { materialCountSheet, observeMaterialCount, approveMaterialCount } from "../data/store";
import { countObservation } from "../domain/physicalCount";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";
import { isWorkflowApproverRole } from "./workflowAuthorization";

function countPermissions(request: FastifyRequest) {
  const session = getSessionFromRequest(request);
  const member = session ? getTaskActionMember(request) : null;
  const roles = ["student", "lead", "mentor", "admin"];
  const counter = session && roles.includes(session.role) && member && roles.includes(member.role) ? member.id : null;
  return { counter, canApprove: Boolean(counter && isWorkflowApproverRole(session?.role) && isWorkflowApproverRole(member?.role)) };
}

export function registerMaterialCountRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/materials/:materialId/counts";
  type Params = { materialId: string };
  app.get<{ Params: Params }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const permissions = countPermissions(request);
    return { ...materialCountSheet(request.params.materialId), canCount: Boolean(permissions.counter), canApprove: permissions.canApprove };
  });
  app.post<{ Params: Params; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const { counter } = countPermissions(request);
    if (!counter) return reply.code(403).send({ message: "A signed-in roster member must record the count." });
    const parsed = parseRouteInput(countObservation, request.body, reply, "Invalid physical count.");
    if (!parsed) return reply;
    return { item: observeMaterialCount(request.params.materialId, parsed.data, counter) };
  });
  app.post<{ Params: Params & { countId: string } }>(path + "/:countId/approve", { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const { counter, canApprove } = countPermissions(request);
    if (!canApprove || !counter) return reply.code(403).send({ message: "A signed-in roster mentor or admin must reconcile this count." });
    return { item: approveMaterialCount(request.params.materialId, request.params.countId, counter) };
  });
}
