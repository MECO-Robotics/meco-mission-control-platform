import type { FastifyReply, FastifyRequest } from "fastify";
import { getSessionFromRequest, isAuthEnabled } from "../auth/authService";
import { getMembers } from "../data/store";
import { isWorkflowApproverRole } from "./workflowAuthorization";

export const hasWorkflowApprovalPermission = (
  request: FastifyRequest,
) => {
  if (!isAuthEnabled()) {
    return true;
  }

  return isWorkflowApproverRole(getSessionFromRequest(request)?.role);
};

export const requireWorkflowApprovalPermission = (
  request: FastifyRequest,
  reply: FastifyReply,
  message: string,
) => {
  if (hasWorkflowApprovalPermission(request)) {
    return true;
  }

  reply.code(403).send({ message });
  return false;
};

export const getTaskActionMember = (request: FastifyRequest) => {
  const members = getMembers();

  if (!isAuthEnabled()) {
    return (
      members.find((member) => member.role === "student" || member.role === "lead") ??
      null
    );
  }

  const session = getSessionFromRequest(request);
  const accountId = session?.accountId?.trim().toLowerCase();
  const email = session?.email?.trim().toLowerCase();
  const exactMatch = members.find((member) => {
    return (
      member.id.trim().toLowerCase() === accountId ||
      member.email?.trim().toLowerCase() === email
    );
  });

  if (exactMatch) {
    return exactMatch;
  }

  return null;
};

export const getWorkflowApprovalMember = (request: FastifyRequest) => {
  if (!isAuthEnabled()) {
    return getMembers().find((member) => member.role === "mentor" || member.role === "admin") ?? null;
  }

  const actor = getTaskActionMember(request);
  return actor && isWorkflowApproverRole(actor.role) ? actor : null;
};

export const readAuditRequestId = (request: FastifyRequest) => {
  const requestId = request.id;
  return typeof requestId === "string" && requestId.trim().length > 0
    ? requestId
    : null;
};

export const buildTaskAuditContext = (
  request: FastifyRequest,
  actorMemberId?: string | null,
) => ({
  actorMemberId: actorMemberId ?? getTaskActionMember(request)?.id ?? null,
  requestId: readAuditRequestId(request),
});
