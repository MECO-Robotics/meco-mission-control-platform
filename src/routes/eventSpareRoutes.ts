import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { changeEventSpares, eventSpareSheet, getSnapshot } from "../data/store";
import { heldSpares, spareCommand } from "../domain/eventSpares";
import { getTaskActionMember } from "./workflowActors";
import { parseRouteInput } from "./helpers/parseRouteInput";

function writer(request: FastifyRequest) {
  const roles = ["lead", "mentor", "admin"];
  const session = getSessionFromRequest(request);
  const member = session && roles.includes(session.role) ? getTaskActionMember(request) : null;
  return member && roles.includes(member.role) ? member : null;
}

export function registerEventSpareRoutes(app: FastifyInstance, authorize: (req: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/materials/:materialId/event-spares";
  app.get("/api/event-spares/stock", async (request, reply) => {
    if (!authorize(request, reply)) return;
    const snapshot = getSnapshot();
    const today = new Date().toISOString().slice(0, 10);
    const holds = snapshot.eventSpares ?? [];
    return { stock: snapshot.materials.map(item => ({ id: item.id, onHand: item.onHandQuantity, held: heldSpares(holds, item.id, today) })) };
  });
  app.get<{ Params: { materialId: string } }>(path, async (request, reply) => {
    if (!authorize(request, reply)) return;
    return { ...eventSpareSheet(request.params.materialId), canWrite: Boolean(writer(request)) };
  });
  app.post<{ Params: { materialId: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const actor = writer(request);
    if (!actor) return reply.code(403).send({ message: "A roster-linked lead, mentor or admin must change event reservations." });
    const command = parseRouteInput(spareCommand, request.body, reply, "Invalid event spare change.");
    if (!command) return reply;
    changeEventSpares(request.params.materialId, command.data, actor);
    return { ...eventSpareSheet(request.params.materialId), canWrite: true };
  });
}
