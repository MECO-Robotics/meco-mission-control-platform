import type { ReadonlyData, SnapshotView, Task } from "./types";
import { partInstanceMechanismId, partInstanceSubsystemId } from "./partInstanceLocation";
import { uniqueIds } from "./ids";
import { z } from "zod";

export const taskTargetsSchema = z.object({
  workstreamIds: z.array(z.string().trim().min(1)),
  subsystemIds: z.array(z.string().trim().min(1)),
  mechanismIds: z.array(z.string().trim().min(1)),
  partInstanceIds: z.array(z.string().trim().min(1)),
});

export type TaskTargets = z.infer<typeof taskTargetsSchema>;

export function tasksByTarget(tasks: SnapshotView["tasks"], field: keyof TaskTargets) {
  const grouped = new Map<string, ReadonlyData<Task>[]>();
  for (const task of tasks) {
    const ids = task[field];
    for (const id of ids) {
      const group = grouped.get(id);
      if (group) group.push(task);
      else grouped.set(id, [task]);
    }
  }
  return grouped;
}

export const taskRecordTargetsSchema = taskTargetsSchema.loose().extend({
  completionScopeReviewOrder: z.number().int().nonnegative().optional(),
}).refine(
  (task) => taskTargetsSchema.keyof().options.every((field) =>
    !(field.slice(0, -1) in task) && new Set(task[field]).size === task[field].length,
  ),
  "Task records require unique target arrays without singular target mirrors.",
);


export function normalizeTaskAssigneeIds(ids: readonly string[] | undefined, ownerId: string | null) {
  return uniqueIds(ids?.length ? ids : [ownerId]);
}

export function normalizeTaskTargetIds(
  snapshot: SnapshotView,
  input: Partial<ReadonlyData<TaskTargets>>,
  fallback?: ReadonlyData<TaskTargets>,
) {
  const partInstanceIds = uniqueIds(input.partInstanceIds ?? fallback?.partInstanceIds ?? []);
  const parts = partInstanceIds.flatMap((id) => snapshot.partInstances.find((part) => part.id === id) ?? []);
  const mechanismIds = uniqueIds([
    ...(input.mechanismIds ?? fallback?.mechanismIds ?? []),
    ...parts.map(partInstanceMechanismId),
  ]);
  const mechanisms = mechanismIds.flatMap((id) => snapshot.mechanisms.find((mechanism) => mechanism.id === id) ?? []);
  return {
    workstreamIds: uniqueIds(input.workstreamIds ?? fallback?.workstreamIds ?? []),
    subsystemIds: uniqueIds([
      ...(input.subsystemIds ?? fallback?.subsystemIds ?? []),
      ...mechanisms.map((mechanism) => mechanism.subsystemId),
      ...parts.map(partInstanceSubsystemId),
    ]),
    mechanismIds,
    partInstanceIds,
  };
}
