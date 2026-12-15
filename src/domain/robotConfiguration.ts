import { z } from "zod";
const key = z.string().trim().min(1).max(200);
const fitted = z.object({
  instanceId: key, definitionId: key, mechanismId: key.nullable(), name: z.string(), revision: z.string(), installed: z.boolean(),
}).strict();
const change = z.object({ instanceId: key, revision: z.string().trim().max(80), installed: z.boolean() }).strict();
export const captureConfiguration = z.object({
  operationId: z.string().regex(/^[\w-]{8,100}$/), robot: z.enum(["practice", "competition"]), label: z.string().trim().min(1).max(120),
  sourceId: key.nullable(), basis: key, changes: z.array(change).max(1000), additions: z.array(key).max(1000), evidence: z.array(z.object({ id: key, basis: key }).strict()).max(100),
}).strict();
export const configurationRecord = z.object({
  id: key, subsystemId: key, projectId: key, subsystemName: z.string(), capturedAt: z.iso.datetime(),
  actorId: key, actorName: z.string(), request: captureConfiguration, parts: z.array(fitted),
  results: z.array(z.object({ id: key, title: z.string(), status: z.string(), basis: key, targetRevisions: z.record(z.string(), z.string()), instanceIds: z.array(key), subsystemWide: z.boolean() }).strict()),
}).strict();
export type Configuration = z.infer<typeof configurationRecord>;
export type ConfigurationRequest = z.infer<typeof captureConfiguration>;
export type FittedPart = z.infer<typeof fitted>;
