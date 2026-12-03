import { selectionBoard, selectionCommand } from "../domain/allianceSelection";
import { coverageChange, coverageView } from "../domain/scoutCoverage";
import { z } from "zod";
import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { recordAllianceSelection, getSnapshot, prepareScoutingSheet, uploadScoutEntries, saveScoutCoverage } from "../data/store";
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
  function shift(req: Request) {
    const state = getSnapshot();
    const actor = context(req);
    const session = getSessionFromRequest(req);
    const member = actor && state.members.find(row => row.id === actor.id);
    const roles = ["lead", "mentor", "admin"];
    const canManage = Boolean(session && member && roles.includes(session.role) && roles.includes(member.role));
    return { actor, canManage, crew: turnaroundCrew(state, req.params.eventId), ...coverageView(state.scoutCoverage ?? [], state.scoutingSheets ?? [], req.params.eventId) };
  }
  function selection(req: Request) {
    const { canManage } = shift(req);
    const state = getSnapshot();
    return { canManage, ...selectionBoard(state.allianceSelections ?? [], req.params.eventId) };
  }
  app.get<{ Params: { eventId: string } }>(path + "/selection", async (req, reply) => {
    if (authorize(req, reply)) return selection(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/selection", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = shift(req);
    if (!actor || !canManage) return reply.code(403).send({ message: "An active strategy lead, mentor or administrator must sign selection decisions." });
    const input = parseRouteInput(selectionCommand, req.body, reply, "Invalid selection decision.");
    if (!input) return reply;
    recordAllianceSelection(req.params.eventId, input.data, actor);
    return selection(req);
  });
  app.get<{ Params: { eventId: string } }>(path + "/coverage", async (req, reply) => {
    if (authorize(req, reply)) return shift(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/coverage", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = shift(req);
    if (!actor || !canManage) return reply.code(403).send({ message: "An active event lead, mentor or administrator must change scout coverage." });
    const command = parseRouteInput(coverageChange, req.body, reply, "Invalid shift assignment.");
    if (!command) return reply;
    saveScoutCoverage(req.params.eventId, command.data, actor);
    return shift(req);
  });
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
    const coverage = shift(req);
    return { scoutName: actor.name, assignments: coverage.slots.filter(slot => slot.scoutId === actor.id && !slot.complete).map(({ match, station }) => ({ match, station })) };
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
