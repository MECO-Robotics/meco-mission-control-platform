import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest } from "../auth/authService";
import { getSnapshot, recordDriveReview } from "../data/store";
import {
  driveCommand,
  driveEvidenceSheet,
  driveEvidenceView,
} from "../domain/driveEvidence";
import { parseRouteInput } from "./helpers/parseRouteInput";
import { getTaskActionMember } from "./workflowActors";

export function registerDriveEvidenceRoutes(
  app: FastifyInstance,
  authorize: (req: FastifyRequest, reply: FastifyReply) => boolean,
) {
  const path = "/api/reports/:sourceId/drive-evidence";
  type Req = FastifyRequest<{ Params: { sourceId: string }; Body: unknown }>;
  function actor(req: Req, sheet: ReturnType<typeof driveEvidenceSheet>) {
    const session = getSessionFromRequest(req),
      member =
        session && ["student", "lead", "mentor", "admin"].includes(session.role)
          ? getTaskActionMember(req)
          : null;
    return sheet.crew.find((row) => row.id === member?.id);
  }
  app.get<{ Params: { sourceId: string }; Body: unknown }>(
    path,
    async (req, reply) => {
      if (!authorize(req, reply)) return;
      const sheet = driveEvidenceSheet(getSnapshot(), req.params.sourceId);
      return {
        ...driveEvidenceView(sheet),
        canWrite: Boolean(actor(req, sheet)),
      };
    },
  );
  app.post<{ Params: { sourceId: string }; Body: unknown }>(
    path,
    { config: { snapshotMutation: true } },
    async (req, reply) => {
      if (!authorize(req, reply)) return;
      const signer = actor(
        req,
        driveEvidenceSheet(getSnapshot(), req.params.sourceId),
      );
      if (!signer)
        return reply
          .code(403)
          .send({ message: "Sign in as a drive-team project season member." });
      const parsed = parseRouteInput(
        driveCommand,
        req.body,
        reply,
        "Invalid drive evidence entry.",
      );
      if (!parsed) return reply;
      const result = recordDriveReview(
        req.params.sourceId,
        parsed.data,
        signer,
      );
      return {
        item: driveEvidenceView(
          driveEvidenceSheet(getSnapshot(), req.params.sourceId),
        ).reviews.find((review) => review.id === result.id),
      };
    },
  );
}
