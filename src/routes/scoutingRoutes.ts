import { reviewCommand, reviewGroups } from "../domain/observationReview";
import { z } from "zod";
import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, prepareScoutingSheet, uploadScoutEntries, recordObservationReview } from "../data/store";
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
  function reviews(req: Request) {
    const eventId = req.params.eventId;
    const state = getSnapshot();
    const actor = context(req);
    const member = actor && state.members.find(row => row.id === actor.id);
    const roles = ["lead", "mentor", "admin"];
    const canManage = Boolean(member && roles.includes(member.role) && roles.includes(getSessionFromRequest(req)?.role ?? ""));
    return { actor, canManage, crew: turnaroundCrew(state, eventId), groups: reviewGroups(state.scoutingSheets ?? [], state.observationReviews ?? [], eventId) };
  }
  app.get<{ Params: { eventId: string } }>(path + "/reviews", async (req, reply) => {
    if (authorize(req, reply)) return reviews(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/reviews", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = reviews(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active competition crew member." });
    const input = parseRouteInput(reviewCommand, req.body, reply, "Invalid observation review entry.");
    if (!input) return reply;
    recordObservationReview(req.params.eventId, input.data, actor, canManage);
    return reviews(req);
  });
  app.get<{ Params: { eventId: string } }>(path, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const actor = context(req);
    const records = (getSnapshot().scoutingSheets ?? []).filter(sheet => sheet.eventId === req.params.eventId)
      .flatMap(sheet => sheet.entries.map(row => ({ ...row, scoutId: sheet.scoutId, scoutName: sheet.scoutName })));
    const state = getSnapshot();
    const decisions = reviewGroups(state.scoutingSheets ?? [], state.observationReviews ?? [], req.params.eventId).flatMap(group => {
      const accepted = group.history.map(entry => entry.command.kind).lastIndexOf("accept");
      if (accepted < 1) return [];
      const signature = group.history[accepted];
      const review = group.history[accepted - 1].command;
      if (review.kind !== "review" || signature.command.kind !== "accept") return [];
      return [{ match: group.match, team: group.team, finding: review.finding, lead: signature.actorName, rationale: signature.command.note,
        needsReview: group.changed || accepted !== group.history.length - 1 }];
    });
    return { actor: actor ?? null, records, decisions };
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
