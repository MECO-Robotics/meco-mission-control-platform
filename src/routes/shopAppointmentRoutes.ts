import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, shopAppointmentSheet, changeShopAppointment } from "../data/store";
import { shopCommand, appointmentPairing } from "../domain/shopAppointment";
import { isActiveInSeason } from "../domain/seasonMembership";
import { getTaskActionMember } from "./workflowActors";
import { parseRouteInput } from "./helpers/parseRouteInput";

export function registerShopAppointmentRoutes(app: FastifyInstance, authorize: (req: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/tasks/:taskId/shop-appointments";
  type Request = FastifyRequest<{ Params: { taskId: string }; Body: unknown }>;
  function read(req: Request) {
    const taskId = req.params.taskId;
    const snapshot = getSnapshot();
    const sheet = shopAppointmentSheet(taskId);
    const season = snapshot.projects.find(row => row.id === sheet.task.projectId)?.seasonId;
    const session = getSessionFromRequest(req);
    const internal = ["student", "lead", "mentor", "admin"];
    const linked = session && internal.includes(session.role) ? getTaskActionMember(req) : null;
    const actor = linked && season && internal.includes(linked.role) && isActiveInSeason(linked, season) ? linked : null;
    const elevated = Boolean(actor && session && ["mentor", "admin"].includes(session.role) && ["mentor", "admin"].includes(actor.role));
    const pairing = sheet.pairing;
    const canBook = Boolean(actor && pairing && !sheet.issue && (elevated || [pairing.supervisorId, pairing.operatorId].includes(actor.id)));
    const slots = sheet.appointments.map(slot => {
      const current = appointmentPairing(snapshot, slot.taskId);
      const ownerTask = snapshot.tasks.find(task => task.id === slot.taskId);
      const ownerSeason = snapshot.projects.find(project => project.id === ownerTask?.projectId)?.seasonId;
      const canAccessOwner = actor && ownerSeason && isActiveInSeason(actor, ownerSeason);
      const finished = Date.parse(slot.booked.end) <= Date.now();
      const issue = !finished && !slot.withdrawal && (current.issue || current.pairing?.id !== slot.booked.pairingId) ? "Pairing changed. Withdraw and rebook before use." : null;
      return { ...slot, issue, canWithdraw: Boolean(actor && canAccessOwner && !slot.withdrawal && !finished && (elevated || [slot.actorId, slot.operatorId, slot.mentorId].includes(actor.id))) };
    });
    return { actor, elevated, view: { canBook, issue: sheet.issue, pairing, slots } };
  }
  app.get<{ Params: { taskId: string } }>(path, async (req, reply) => {
    if (!authorize(req, reply)) return;
    return read(req).view;
  });
  app.post<{ Params: { taskId: string }; Body: unknown }>(path, { config: { snapshotMutation: true } }, async (req, reply) => {
    if (!authorize(req, reply)) return;
    const { actor, elevated } = read(req);
    if (!actor) return reply.code(403).send({ message: "Sign in with an active season roster account to change the shop schedule." });
    const parsed = parseRouteInput(shopCommand, req.body, reply, "Invalid shop appointment.");
    if (!parsed) return reply;
    changeShopAppointment(req.params.taskId, parsed.data, actor, elevated);
    return { item: { saved: true } };
  });
}
