import { z } from "zod";
import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, prepareScoutingSheet, uploadScoutEntries } from "../data/store";
import { turnaroundCrew } from "../domain/matchTurnaround";
import { sheetImport, sheetKey } from "../domain/scoutingSheet";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerScoutingRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/milestones/:eventId/scouting";
  type Request = FastifyRequest<{ Params: { eventId: string }; Body: unknown }>;
  function context(req: Request) {
    const state = getSnapshot();
    const crew = turnaroundCrew(state, req.params.eventId);
    const session = getSessionFromRequest(req);
    const linked = session && ["mentor", "admin", "student", "lead"].includes(session.role) ? getTaskActionMember(req) : null;
    return crew.find(row => row.id === linked?.id);
  }
  app.get<{ Params: { eventId: string } }>(path, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const actor = context(req);
    const records = (getSnapshot().scoutingSheets ?? []).filter(sheet => sheet.eventId === req.params.eventId)
      .flatMap(sheet => sheet.entries.map(row => ({ ...row, scoutId: sheet.scoutId, scoutName: sheet.scoutName })));
    return { actor: actor ?? null, records };
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/prepare", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const actor = context(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active event scout." });
    const body = parseRouteInput(z.object({ token: sheetKey }).strict(), req.body, reply, "Invalid worksheet key.");
    if (!body) return reply;
    prepareScoutingSheet(req.params.eventId, body.data.token, actor);
    return { scoutName: actor.name };
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/import", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const actor = context(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active event scout to submit this file." });
    const body = parseRouteInput(sheetImport, req.body, reply, "Invalid worksheet file. Export a completed scouting file.");
    if (!body) return reply;
    return { saved: uploadScoutEntries(req.params.eventId, body.data, actor) };
  });
}
