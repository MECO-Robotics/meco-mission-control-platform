import { isDeepStrictEqual } from "node:util";
import { createTaskDependency, getTaskDependencies, removeTaskDependency, type AuditMutationContext, type TaskDependencyInput } from "../../data/store";
import { normalizeTaskTargets } from "./taskTargets";
import { normalizeTaskAssigneeIds } from "../../domain/taskTargets";
import { wouldCreateHardTaskDependencyCycle } from "../../domain/taskDependencyState";
import type { ReadonlyData, Task } from "../../domain/types";

function conflict(field: string): never {
  throw Object.assign(new Error(`This task's ${field} changed since you opened it. Refresh and reopen the task to review the latest changes.`), { statusCode: 409 });
}

export function pendingTaskFields<T extends Partial<Task>>(task: ReadonlyData<Task>, fields: T, expected?: Record<string, unknown>): T {
  if (!expected) return fields;
  const pending = { ...fields };
  // Compare the persisted representation: target parents are inferred and assignment falls back to the owner.
  const normalized = {
    ...fields, ...normalizeTaskTargets(fields, task),
    assigneeIds: normalizeTaskAssigneeIds(fields.assigneeIds ?? task.assigneeIds, fields.ownerId === undefined ? task.ownerId : fields.ownerId),
  };
  for (const key of Object.keys(fields) as (keyof T & keyof Task)[]) {
    if (!Object.hasOwn(expected, key)) {
      throw Object.assign(new Error(`Missing original value for ${key}.`), { statusCode: 400 });
    }
    const current = task[key] ?? (key === "photoUrl" ? "" : null);
    if (isDeepStrictEqual(current, normalized[key]) || isDeepStrictEqual(expected[key], fields[key])) delete pending[key];
    else if (!isDeepStrictEqual(current, expected[key])) conflict(key);
  }
  return pending;
}

export function applyEditedTaskDependencies(taskId: string, edit: { before: TaskDependencyInput[]; after: TaskDependencyInput[] },
  validTarget: (kind: TaskDependencyInput["kind"], id: string) => boolean, audit: AuditMutationContext) {
  const existing = getTaskDependencies().filter(edge => edge.taskId === taskId);
  const value = ({ id: _id, createdAt: _createdAt, ...fields }: typeof existing[number]) => fields;
  if ([...edit.before, ...edit.after].some(edge => edge.taskId !== taskId)) {
    throw Object.assign(new Error("Dependencies must belong to the edited task."), { statusCode: 400 });
  }
  // Dependencies have no display order. Match each occurrence separately while preserving IDs of surviving edges.
  const difference = (desired: TaskDependencyInput[]) => {
    const remaining = [...existing];
    const added = desired.filter(edge => {
      const index = remaining.findIndex(record => isDeepStrictEqual(value(record), edge));
      if (index === -1) return true;
      remaining.splice(index, 1);
      return false;
    });
    return { remaining, added };
  };
  const { remaining, added } = difference(edit.after);
  if (!remaining.length && !added.length) return;
  const before = difference(edit.before);
  if (before.remaining.length || before.added.length) conflict("dependencies");
  for (const record of remaining) removeTaskDependency(record.id, audit);
  for (const edge of added) {
    if (!validTarget(edge.kind, edge.refId) || (edge.kind === "task" && (edge.refId === taskId ||
      (edge.dependencyType === "hard" && wouldCreateHardTaskDependencyCycle(getTaskDependencies(), taskId, edge.refId))))) {
      throw Object.assign(new Error("Choose an existing dependency target without creating a cycle."), { statusCode: 400 });
    }
    createTaskDependency(edge, audit);
  }
}
