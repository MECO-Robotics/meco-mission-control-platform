import { formDesk, formScope, formPublication, sourceMeasurements } from "../domain/scoutingForm";
import { reviewCommand, reviewGroups } from "../domain/observationReview";
import { interviewCommand, interviewSources, interviewState } from "../domain/pitInterview";
import { selectionBoard, selectionCommand } from "../domain/allianceSelection";
import { briefCommand, briefState } from "../domain/matchBrief";
import { coverageChange, coverageView } from "../domain/scoutCoverage";
import { z } from "zod";
import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { publishScoutForm, recordMatchBrief, recordAllianceSelection, recordPitInterview, getSnapshot, prepareScoutingSheet, uploadScoutEntries, recordObservationReview, saveScoutCoverage } from "../data/store";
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
    if (state.scoutingForms?.some(f=>f.eventId===req.params.eventId)) formScope(state,req.params.eventId);
    const session = getSessionFromRequest(req);
    const linked = session && ["mentor", "admin", "student", "lead"].includes(session.role) ? getTaskActionMember(req) : null;
    const actor = crew.find(row => row.id === linked?.id);
    const managers = ["lead", "mentor", "admin"];
    const canManage = Boolean(session && linked && actor && managers.includes(session.role) && managers.includes(linked.role));
    return { actor, canManage, crew };
  }
  function shift(req: Request) {
    const state = getSnapshot();
    return { ...context(req), ...coverageView(state.scoutCoverage ?? [], state.scoutingSheets ?? [], req.params.eventId) };
  }
  function selection(req: Request) {
    const { canManage } = context(req);
    const state = getSnapshot();
    return { canManage, ...selectionBoard(state.allianceSelections ?? [], req.params.eventId) };
  }
  app.get<{ Params: { eventId: string } }>(path + "/selection", async (req, reply) => {
    if (authorize(req, reply)) return selection(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/selection", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = context(req);
    if (!actor || !canManage) return reply.code(403).send({ message: "An active strategy lead, mentor or administrator must sign selection decisions." });
    const input = parseRouteInput(selectionCommand, req.body, reply, "Invalid selection decision.");
    if (!input) return reply;
    recordAllianceSelection(req.params.eventId, input.data, actor);
    return selection(req);
  });
  function briefs(req: Request) {
    const { actor, canManage } = context(req);
    const rows = (getSnapshot().matchBriefs ?? []).filter(b => b.eventId === req.params.eventId);
    return { actor, canManage, briefs: rows.map(brief => ({...brief, ...briefState(brief),
      issued: brief.history.filter(row=>row.command.kind==="issue").map(row=>({id:row.command.operationId,actorName:row.actorName,at:row.at,...briefState(brief,row.command.operationId)}))})) };
  }
  app.get<{ Params: { eventId: string } }>(path + "/match-briefs", async (req,reply) => { if (authorize(req,reply)) return briefs(req); });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/match-briefs", {config:{snapshotMutation:true}}, async (req,reply) => {
    if (!authorize(req,reply)) return;
    const { actor, canManage } = context(req);
    if (!actor) return reply.code(403).send({message:"Sign in as an active competition crew member."});
    const body = parseRouteInput(briefCommand,req.body,reply,"Invalid match brief entry.");
    if (!body) return reply;
    recordMatchBrief(req.params.eventId,body.data,actor,canManage);
    return {item:true};
  });
  app.get<{ Params: { eventId: string } }>(path + "/forms", async (req,reply)=>{
    if(!authorize(req,reply))return;
    const {canManage}=context(req);return {...formDesk(getSnapshot(),req.params.eventId),canManage};
  });
  app.post<{ Params: { eventId: string };Body:unknown }>(path + "/forms",{config:{snapshotMutation:true}},async(req,reply)=>{
    if(!authorize(req,reply))return;
    const {actor,canManage}=context(req);
    if(!actor || !canManage)return reply.code(403).send({message:"An active strategy lead, mentor or administrator must publish scouting forms."});
    const parsed=parseRouteInput(formPublication,req.body,reply,"Invalid scouting form publication.");
    if(!parsed)return reply;
    publishScoutForm(req.params.eventId,parsed.data,actor);return {item:true};
  });
  app.get<{ Params: { eventId: string } }>(path + "/coverage", async (req, reply) => {
    if (authorize(req, reply)) return shift(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/coverage", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = context(req);
    if (!actor || !canManage) return reply.code(403).send({ message: "An active event lead, mentor or administrator must change scout coverage." });
    const command = parseRouteInput(coverageChange, req.body, reply, "Invalid shift assignment.");
    if (!command) return reply;
    saveScoutCoverage(req.params.eventId, command.data, actor);
    return shift(req);
  });
  function reviews(req: Request) {
    const eventId = req.params.eventId;
    const state = getSnapshot();
    return { ...context(req), groups: reviewGroups(state.scoutingSheets ?? [], state.observationReviews ?? [], eventId) };
  }
  app.get<{ Params: { eventId: string } }>(path + "/reviews", async (req, reply) => {
    if (authorize(req, reply)) return reviews(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/reviews", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = context(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active competition crew member." });
    const input = parseRouteInput(reviewCommand, req.body, reply, "Invalid observation review entry.");
    if (!input) return reply;
    recordObservationReview(req.params.eventId, input.data, actor, canManage);
    return reviews(req);
  });
  function interviews(req: Request) {
    const state = getSnapshot(), eventId = req.params.eventId;
    const { actor, canManage, crew } = context(req);
    const visits = (state.pitInterviews ?? []).filter(row => row.eventId === eventId).map(row => ({ ...row, ...interviewState(row) }));
    return { actor, canManage, crew, visits, sources: interviewSources(state.scoutingSheets ?? [], eventId) };
  }
  app.get<{ Params: { eventId: string } }>(path + "/pit-visits", async (req, reply) => {
    if (authorize(req, reply)) return interviews(req);
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/pit-visits", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, canManage } = context(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active competition crew member." });
    const input = parseRouteInput(interviewCommand, req.body, reply, "Invalid pit visit.");
    if (!input) return reply;
    recordPitInterview(req.params.eventId, input.data, actor, canManage);
    return interviews(req);
  });
  app.get<{ Params: { eventId: string } }>(path, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor } = context(req);
    const records = (getSnapshot().scoutingSheets ?? []).filter(sheet => sheet.eventId === req.params.eventId)
      .flatMap(sheet => sheet.entries.map(row => ({ ...row, measures:sourceMeasurements(sheet.form,row.data.metrics), scoutId: sheet.scoutId, scoutName: sheet.scoutName })));
    const state = getSnapshot();
    const decisions = reviewGroups(state.scoutingSheets ?? [], state.observationReviews ?? [], req.params.eventId).flatMap(group => {
      const accepted = group.history.map(entry => entry.command.kind).lastIndexOf("accept");
      if (accepted < 1) return [];
      const signature = group.history[accepted];
      const review = group.history[accepted - 1].command;
      if (review.kind !== "review" || signature.command.kind !== "accept") return [];
      return [{ match: group.match, team: group.team, finding: review.finding, measures:group.measures.flatMap(m=>review.finding.metrics?.[m.id] === undefined ? [] : [{...m,value:review.finding.metrics[m.id]}]), lead: signature.actorName, rationale: signature.command.note,
        needsReview: group.changed || accepted !== group.history.length - 1 }];
    });
    return { actor: actor ?? null, records, decisions };
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/prepare", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor } = context(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active event scout." });
    const body = parseRouteInput(z.object({ token: sheetKey }).strict(), req.body, reply, "Invalid worksheet key.");
    if (!body) return reply;
    const form=prepareScoutingSheet(req.params.eventId, body.data.token, actor);
    const coverage = shift(req);
    return { form, scoutName: actor.name, assignments: coverage.slots.filter(slot => slot.scoutId === actor.id && !slot.complete).map(({ match, station }) => ({ match, station })) };
  });
  app.post<{ Params: { eventId: string }; Body: unknown }>(path + "/import", { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor } = context(req);
    if (!actor) return reply.code(403).send({ message: "Sign in as an active event scout to submit this file." });
    const body = parseRouteInput(sheetImport, req.body, reply, "Invalid worksheet file. Export a completed scouting file.");
    if (!body) return reply;
    return { saved: uploadScoutEntries(req.params.eventId, body.data, actor) };
  });
}
