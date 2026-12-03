import type { FastifyInstance, FastifyRequest, FastifyReply } from "fastify";
import { getSnapshot, recordStudentHandoff } from "../data/store";
import { getSessionFromRequest } from "../auth/authService";
import { getTaskActionMember } from "./workflowActors";
import { parseRouteInput } from "./helpers/parseRouteInput";
import {
  successionSheet,
  successionState,
  successionCommand,
} from "../domain/studentSuccession";

export function registerStudentSuccessionRoutes(
  app: FastifyInstance,
  authorize: (req: FastifyRequest, reply: FastifyReply) => boolean,
) {
  const path = "/api/student-handoffs/:seasonId";
  type Request = FastifyRequest<{
    Params: { seasonId: string };
    Body: unknown;
  }>;
  function context(req: Request) {
    const sheet = successionSheet(getSnapshot(), req.params.seasonId),
      session = getSessionFromRequest(req);
    const role = ["student", "lead", "mentor", "admin"],
      leads = ["lead", "mentor", "admin"];
    const member =
      session && role.includes(session.role) ? getTaskActionMember(req) : null;
    const actor =
      member &&
      role.includes(member.role) &&
      (sheet.crew.some((m) => m.id === member.id) ||
        sheet.handoffs.some((h) => h.outgoing.id === member.id))
        ? { id: member.id, name: member.name }
        : null;
    const manager = Boolean(
      actor &&
        session &&
        member &&
        leads.includes(session.role) &&
        leads.includes(member.role) &&
        sheet.crew.some((m) => m.id === member.id),
    );
    return { sheet, actor, manager };
  }
  app.get<{ Params: { seasonId: string }; Body: unknown }>(
    path,
    async (req, reply) => {
      if (!authorize(req, reply)) return;
      const { sheet, actor, manager } = context(req);
      if (!actor)
        return reply
          .code(403)
          .send({
            message:
              "Only receiving-season crew or an outgoing holder can read these handoffs.",
          });
      const receiving = sheet.crew.some((m) => m.id === actor.id);
      if (!receiving)
        return {
          actorId: actor.id,
          manager: false,
          students: [],
          former: [],
          seasons: [],
          proofs: [],
          handoffs: sheet.handoffs
            .filter((h) => h.outgoing.id === actor.id)
            .map((h) => ({ ...h, ...successionState(h) })),
        };
      return {
        actorId: actor.id,
        manager,
        students: sheet.crew
          .filter((m) => m.role === "student" || m.role === "lead")
          .map(({ id, name }) => ({ id, name })),
        former: sheet.former,
        seasons: sheet.previousSeasons.map(({ id, name }) => ({ id, name })),
        proofs: sheet.proofs
          .filter((p) => actor && p.people.includes(actor.id))
          .map(({ id, kind, label, date }) => ({ id, kind, label, date })),
        handoffs: sheet.handoffs.map((h) => ({ ...h, ...successionState(h) })),
      };
    },
  );
  app.post<{ Params: { seasonId: string }; Body: unknown }>(
    path,
    { config: { snapshotMutation: true } },
    async (req, reply) => {
      if (!authorize(req, reply)) return;
      const { actor, manager } = context(req);
      if (!actor)
        return reply
          .code(403)
          .send({ message: "Sign in as a linked crew member." });
      const parsed = parseRouteInput(
        successionCommand,
        req.body,
        reply,
        "Invalid handoff entry.",
      );
      if (!parsed) return reply;
      return {
        item: recordStudentHandoff(
          req.params.seasonId,
          parsed.data,
          actor,
          manager,
        ),
      };
    },
  );
}
