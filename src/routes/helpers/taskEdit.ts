import { isDeepStrictEqual } from "node:util";
import { normalizeTaskTargets } from "./taskTargets";
import { normalizeTaskAssigneeIds } from "../../domain/taskTargets";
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
