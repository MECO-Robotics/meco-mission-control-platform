import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getLinearStock, layoutLinearStock, recordLinearStock } from "../data/store";
import { cutCommand, layoutRequest } from "../domain/linearStock";
import { getTaskActionMember } from "./workflowActors";
import { parseRouteInput } from "./helpers/parseRouteInput";

export function registerLinearStockRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/materials/:materialId/cutting";
  type Params = { materialId: string };
  function operator(request: FastifyRequest) {
    const session = getSessionFromRequest(request);
    const member = session && getTaskActionMember(request);
    const roles = ["student", "lead", "mentor", "admin"];
    return session && member && roles.includes(session.role) && roles.includes(member.role) ? member.id : null;
  }
  app.get<{ Params: Params }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    return { ...getLinearStock(request.params.materialId), canRecord: Boolean(operator(request)) };
  });
  app.post<{ Params: Params; Body: unknown }>(path + "/layout", async (request, reply) => {
    if (!authorize(request, reply)) return;
    const input = parseRouteInput(layoutRequest, request.body, reply, "Invalid cut list.");
    if (!input) return reply;
    return layoutLinearStock(request.params.materialId, input.data.anchor, input.data.list);
  });
  app.post<{ Params: Params; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const actor = operator(request);
    if (!actor) return reply.code(403).send({ message: "A roster-linked shop member must record physical stock." });
    const input = parseRouteInput(cutCommand, request.body, reply, "Invalid stock cut record.");
    if (!input) return reply;
    return { item: recordLinearStock(request.params.materialId, input.data, actor) };
  });
}
