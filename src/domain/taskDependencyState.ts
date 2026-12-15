import { isDeepStrictEqual } from "node:util";
import type { ReadonlyData, ReadinessStatus, SnapshotView, Task, TaskDependency, TaskDependencyInput, DomainReference } from "./types";
import { deriveMilestoneReadiness, derivePartInstanceReadiness } from "./readiness";

const WORKFLOW_STATUS_ORDER: Record<ReadinessStatus, number> = {
  "not-ready": 0,
  blocked: 1,
  qa: 2,
  ready: 3,
};

function getTaskById(snapshot: SnapshotView, taskId: string) {
  return snapshot.tasks.find((task) => task.id === taskId) ?? null;
}

function getMilestoneById(snapshot: SnapshotView, milestoneId: string) {
  return snapshot.milestones.find((milestone) => milestone.id === milestoneId) ?? null;
}

function getPartInstanceById(snapshot: SnapshotView, partInstanceId: string) {
  return snapshot.partInstances.find((partInstance) => partInstance.id === partInstanceId) ?? null;
}

function isMilestoneDependencySatisfied(
  snapshot: SnapshotView,
  milestoneId: string,
  requiredState: ReadinessStatus | undefined,
) {
  const milestone = getMilestoneById(snapshot, milestoneId);
  if (!milestone) {
    return false;
  }

  const requiredOrder = WORKFLOW_STATUS_ORDER[requiredState ?? "not-ready"];
  const targetOrder = WORKFLOW_STATUS_ORDER[deriveMilestoneReadiness(milestone, snapshot)];

  return targetOrder >= requiredOrder;
}

function isPartInstanceDependencySatisfied(snapshot: SnapshotView, partInstanceId: string, condition: Extract<TaskDependency, { kind: "part-instance" }>['requiredCondition']) {
  const partInstance = getPartInstanceById(snapshot, partInstanceId);
  if (!partInstance) {
    return false;
  }
  if (condition.kind === "physical-location") return partInstance.location.kind === condition.value;
  const requiredOrder = WORKFLOW_STATUS_ORDER[condition.value];
  const targetOrder = WORKFLOW_STATUS_ORDER[derivePartInstanceReadiness(partInstance, snapshot)];
  return targetOrder >= requiredOrder;
}

export function isTaskDependencySatisfied(dependency: TaskDependency, snapshot: SnapshotView) {
  if (dependency.dependencyType === "soft") {
    return true;
  }

  if (dependency.kind === "task") {
    return getTaskById(snapshot, dependency.refId)?.status === dependency.requiredState;
  }

  if (dependency.kind === "part-instance") {
    return isPartInstanceDependencySatisfied(snapshot, dependency.refId, dependency.requiredCondition);
  }

  if (dependency.kind === "milestone") {
    return isMilestoneDependencySatisfied(snapshot, dependency.refId, dependency.requiredState);
  }

  return false;
}

export function getTaskWaitingOnDependencyRecords(
  taskId: string,
  snapshot: SnapshotView,
) {
  return snapshot.taskDependencies.filter(
    (dependency) =>
      dependency.taskId === taskId &&
      dependency.dependencyType !== "soft" &&
      !isTaskDependencySatisfied(dependency, snapshot),
  );
}

function wouldCreateHardTaskDependencyCycle(
  dependencies: readonly TaskDependency[],
  taskId: string,
  prerequisiteTaskId: string,
) {
  const prerequisitesByTask = new Map<string, string[]>();
  for (const dependency of dependencies) {
    if (
      dependency.kind === "task" &&
      dependency.dependencyType === "hard"
    ) {
      const prerequisites = prerequisitesByTask.get(dependency.taskId) ?? [];
      prerequisites.push(dependency.refId);
      prerequisitesByTask.set(dependency.taskId, prerequisites);
    }
  }

  const visited = new Set<string>();
  const pending = [prerequisiteTaskId];

  while (pending.length > 0) {
    const currentTaskId = pending.pop();
    if (!currentTaskId) {
      continue;
    }
    if (currentTaskId === taskId) {
      return true;
    }
    if (visited.has(currentTaskId)) {
      continue;
    }
    visited.add(currentTaskId);
    pending.push(...(prerequisitesByTask.get(currentTaskId) ?? []));
  }

  return false;
}

export function isTaskWaitingOnDependencies(
  task: Pick<ReadonlyData<Task>, "id" | "status">,
  snapshot: SnapshotView,
) {
  return (
    task.status !== "complete" && getTaskWaitingOnDependencyRecords(task.id, snapshot).length > 0
  );
}

export function assertDependencyTargetsCanBeRemoved(
  snapshot: SnapshotView,
  removed: Partial<Record<TaskDependency["kind"], ReadonlySet<string>>>,
) {
  const owned: TaskDependency[] = [];
  for (const edge of snapshot.taskDependencies) {
    if (removed.task?.has(edge.taskId)) owned.push(edge);
    else if (removed[edge.kind]?.has(edge.refId)) {
      throw Object.assign(new Error("Remove dependencies on this target before deleting it."), { statusCode: 409 });
    }
  }
  assertDependenciesCanBeRemoved(snapshot, owned);
}

function assertDependenciesCanBeRemoved(snapshot: SnapshotView, removed: readonly TaskDependency[]) {
  if (!removed.length) return;
  const ids = new Set(removed.map(edge => edge.id));
  const linked = (ref: DomainReference | { kind: "manual" }) => ref.kind === "task-dependency" && ids.has(ref.id);
  const records = [snapshot.artifacts, snapshot.milestoneRequirements, snapshot.qaReports, snapshot.teamReports,
    snapshot.qaRequests, snapshot.testResults, snapshot.qaFindings, snapshot.testFindings, snapshot.designIterations];
  if (snapshot.risks.some(risk => linked(risk.source) || risk.relatedTargets.some(linked)) ||
      records.some(rows => rows?.some(row => row.targetRefs.some(linked)))) {
    throw Object.assign(new Error("Remove linked risk or evidence references before deleting a dependency."), { statusCode: 409 });
  }
}

export function planTaskDependencyEdit(
  snapshot: SnapshotView,
  taskId: string,
  edit: { before: TaskDependencyInput[]; after: TaskDependencyInput[] },
) {
  const existing = snapshot.taskDependencies.filter(edge => edge.taskId === taskId);
  if ([...edit.before, ...edit.after].some(edge => edge.taskId !== taskId)) {
    throw Object.assign(new Error("Dependencies must belong to the edited task."), { statusCode: 400 });
  }

  // Compare unordered lists, consuming each match once even if identical entries occur twice.
  function difference(desired: TaskDependencyInput[]) {
    const remaining = [...existing];
    const added = desired.filter(edge => {
      const index = remaining.findIndex(({ id, createdAt, ...fields }) => isDeepStrictEqual(fields, edge));
      if (index < 0) return true;
      remaining.splice(index, 1);
      return false;
    });
    return { remaining, added };
  }
  const { remaining, added } = difference(edit.after);
  if (!remaining.length && !added.length) return null;
  const before = difference(edit.before);
  if (before.remaining.length || before.added.length) {
    throw Object.assign(new Error("Task dependencies changed. Refresh and reopen the task before editing."), { statusCode: 409 });
  }

  const changes = added.map(edge => {
    const target = edge.kind === "task" ? getTaskById(snapshot, edge.refId)
      : edge.kind === "milestone" ? getMilestoneById(snapshot, edge.refId) : getPartInstanceById(snapshot, edge.refId);
    if (!target || (edge.kind === "task" && (edge.refId === taskId ||
        (edge.dependencyType === "hard" && wouldCreateHardTaskDependencyCycle(snapshot.taskDependencies, taskId, edge.refId))))) {
      throw Object.assign(new Error("Choose an existing dependency target without creating a cycle."), { statusCode: 400 });
    }
    // A condition change keeps links to this target. A different target gets a fresh identity.
    const index = remaining.findIndex(old => old.kind === edge.kind && old.refId === edge.refId);
    return { edge, previous: index < 0 ? undefined : remaining.splice(index, 1)[0] };
  });
  assertDependenciesCanBeRemoved(snapshot, remaining);
  return { removed: remaining, changes };
}
