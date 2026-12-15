import { z } from "zod";

const operationId = z.string().regex(/^[\w-]{8,100}$/);
const quantity = z.number().int().min(1).max(1_000_000);
export const issueEquipment = z.object({
  operationId, materialId: z.string().min(1), team: z.number().int().min(1).max(999999),
  disposition: z.enum(["loan", "donation"]), quantity, due: z.iso.date().nullable(),
}).strict().refine(input => input.disposition === "loan" || input.due === null, "Donations have no return date.");
export const receiveEquipment = z.object({ operationId, quantity }).strict();
export const pitLoanRecord = z.object({
  id: operationId, materialId: z.string(), team: z.number().int().positive(),
  disposition: z.enum(["loan", "donation"]), quantity, due: z.iso.date().nullable(),
  issuedAt: z.iso.datetime(), actorMemberId: z.string().nullable(),
  returns: z.array(z.object({ id: operationId, quantity, at: z.iso.datetime(), actorMemberId: z.string().nullable() })),
}).strict().refine(row => row.disposition === "loan" ? row.returns.reduce((n, r) => n + r.quantity, 0) <= row.quantity : !row.returns.length);
export type PitLoan = z.infer<typeof pitLoanRecord>;
export type IssueEquipment = z.infer<typeof issueEquipment>;
export type ReceiveEquipment = z.infer<typeof receiveEquipment>;
