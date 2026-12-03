import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, recordRetrospective } from "../data/store";
import {
  retrospectiveCommand,
  retrospectiveSheet,
} from "../domain/eventRetrospective";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerEventRetrospectiveRoutes(
  app: FastifyInstance,
  authorize: (request: FastifyRequest, reply: FastifyReply) => boolean,
) {
  const path = "/api/projects/:projectId/event-retrospectives";
  type Req = FastifyRequest<{ Params: { projectId: string }; Body: unknown }>;
  function context(req: Req) {
    const sheet = retrospectiveSheet(getSnapshot(), req.params.projectId);
    const session = getSessionFromRequest(req),
      roles = ["student", "lead", "mentor", "admin"];
    const member =
      session && roles.includes(session.role) ? getTaskActionMember(req) : null;
    const actor = sheet.crew.find((row) => row.id === member?.id),
      leads = ["lead", "mentor", "admin"];
    return {
      sheet,
      actor,
      lead: Boolean(
        actor &&
          member &&
          session &&
          leads.includes(member.role) &&
          leads.includes(session.role),
      ),
    };
  }
  app.get<{ Params: { projectId: string }; Body: unknown }>(
    path,
    async (req, reply) => {
      if (!authorize(req, reply)) return;
      const { sheet, actor, lead } = context(req);
      return { ...sheet, actorId: actor?.id ?? null, lead };
    },
  );
  app.post<{ Params: { projectId: string }; Body: unknown }>(
    path,
    { config: { snapshotMutation: true } },
    async (req, reply) => {
      if (!authorize(req, reply)) return;
      const { actor, lead } = context(req);
      if (!actor)
        return reply
          .code(403)
          .send({ message: "Sign in as a member of this project season." });
      const parsed = parseRouteInput(
        retrospectiveCommand,
        req.body,
        reply,
        "Invalid retrospective entry.",
      );
      if (parsed)
        return {
          item: recordRetrospective(
            req.params.projectId,
            parsed.data,
            actor,
            lead,
          ),
        };
    },
  );
}
