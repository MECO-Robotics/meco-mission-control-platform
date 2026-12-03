import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { revisionSheet, signDisposition } from "../data/store";
import { dispositionCommand, dispositionState } from "../domain/revisionDisposition";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerDispositionRoutes(app: FastifyInstance, authorize: (req: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/revision-dispositions/:id";
  type Request = FastifyRequest<{ Params: { id: string }; Body: unknown }>;
  function view(req: Request) {
    const sheet = revisionSheet(req.params.id);
    const session = getSessionFromRequest(req);
    const linked = getTaskActionMember(req);
    const actor = session && ["student","lead","mentor","admin"].includes(session.role) && sheet.crew.some(row => row.id === linked?.id) ? linked : null;
    const elevated = ["lead","mentor","admin"];
    const canDecide = Boolean(actor && session && elevated.includes(actor.role) && elevated.includes(session.role));
    const changes = sheet.changes.map(change => ({ ...change, targets: change.targets.map(target => ({ ...target, ...dispositionState(change.history, target.id) })) }));
    return { actor, canDecide, response: { actorId: actor?.id ?? null, canDecide, crew: sheet.crew, changes } };
  }
  app.get<{ Params: { id: string } }>(path, async (req, reply) => {
    if (authorize(req, reply)) return view(req).response;
  });
  app.post<{ Params: { id: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const access = view(req);
    if (!access.actor) return reply.code(403).send({ message: "Sign in as an active team member to record a disposition." });
    const input = parseRouteInput(dispositionCommand, req.body, reply, "Invalid revision disposition.");
    if (!input) return reply;
    signDisposition(req.params.id, input.data, access.actor, access.canDecide);
    return { item: input.data.operationId };
  });
}
