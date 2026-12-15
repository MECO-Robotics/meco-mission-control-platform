import type { FastifyInstance, FastifyReply, FastifyRequest } from "fastify";
import { readOutreachRegister, saveOutreachEvidence, saveAwardPacket } from "../data/store";
import { evidenceInput, packetInput } from "../domain/outreachEvidence";
import { parseRouteInput } from "./helpers/parseRouteInput";

export function registerOutreachRoutes(app: FastifyInstance, authorize: (request: FastifyRequest, reply: FastifyReply) => boolean) {
  const path = "/api/outreach/:projectId";
  app.get<{ Params: { projectId: string } }>(path, async (request, reply) => {
    if (authorize(request, reply)) return { item: readOutreachRegister(request.params.projectId) };
  });
  app.put<{ Params: { projectId: string; milestoneId: string }; Body: unknown }>(path + "/activities/:milestoneId", { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const input = parseRouteInput(evidenceInput, request.body, reply, "Enter an activity date, source, and whole aggregate counts.");
    if (input) return { item: saveOutreachEvidence(request.params.projectId, request.params.milestoneId, input.data) };
  });
  app.post<{ Params: { projectId: string }; Body: unknown }>(path + "/packets", { config: { snapshotMutation: true } }, async (request, reply) => {
    if (!authorize(request, reply)) return;
    const input = parseRouteInput(packetInput, request.body, reply, "Enter a snapshot title and valid reporting period.");
    if (input) return { item: saveAwardPacket(request.params.projectId, input.data) };
  });
}
