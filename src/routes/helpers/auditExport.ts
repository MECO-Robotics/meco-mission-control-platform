import { uniqueIds } from "../../domain/ids";
import { isActiveInSeason } from "../../domain/seasonMembership";
import type { AuditAction, ReadonlyData, SnapshotView } from "../../domain/types";

interface AuditExportFilters {
  seasonId?: string;
  projectId?: string;
  entityType?: string;
  from?: string;
  to?: string;
}

type Action = ReadonlyData<AuditAction>;

function seasonMatcher(snapshot: SnapshotView, seasonId: string) {
  function inSeason(rows: readonly { id: string; seasonId?: string }[]) {
    return new Set(rows.filter(row => row.seasonId === seasonId).map(row => row.id));
  }

  const projects = inSeason(snapshot.projects);
  const members = new Set(snapshot.members.filter(m => isActiveInSeason(m, seasonId)).map(m => m.id));
  const parts = snapshot.partDefinitions.filter(part => isActiveInSeason(part, seasonId));
  const entities = new Map<string, Set<string>>([
    ["season", new Set([seasonId])],
    ["meeting", inSeason(snapshot.meetings)],
    ["milestone", inSeason(snapshot.milestones)],
    ["part-definition", new Set(parts.map(part => part.id))],
    ["member", members],
  ]);

  return (action: Action, projectIds: string[]) => {
    const activeSeasonIds = action.detailsJson?.activeSeasonIds;
    return projectIds.some(id => projects.has(id)) ||
      entities.get(action.entityType)?.has(action.entityId) ||
      action.detailsJson?.seasonId === seasonId ||
      (Array.isArray(activeSeasonIds) && activeSeasonIds.includes(seasonId)) ||
      (action.entityType === "member" && action.memberIds?.some(id => id && members.has(id)));
  };
}

function scopeMatcher(snapshot: SnapshotView, { seasonId, projectId }: AuditExportFilters) {
  if (!projectId && !seasonId) return () => true;

  const tasks = new Map(snapshot.tasks.map(task => [task.id, task.projectId]));
  const subsystems = new Map(snapshot.subsystems.map(subsystem => [subsystem.id, subsystem.projectId]));
  const projectByEntity = new Map<string, Map<string, string>>([
    ["task", tasks],
    ["subsystem", subsystems],
    ["risk", new Map(snapshot.risks.map(risk => [risk.id, risk.projectId]))],
  ]);
  const matchesSeason = seasonId && seasonMatcher(snapshot, seasonId);

  return (action: Action) => {
    // Project and season may match through different links on the same action.
    const projectIds = uniqueIds([
      ...(action.projectIds ?? []),
      action.projectId,
      action.taskId && tasks.get(action.taskId),
      action.subsystemId && subsystems.get(action.subsystemId),
      action.entityType === "project"
        ? action.entityId
        : projectByEntity.get(action.entityType)?.get(action.entityId),
    ]);
    return (!projectId || projectIds.includes(projectId)) &&
      (!matchesSeason || matchesSeason(action, projectIds));
  };
}

export function filterAuditActions(snapshot: SnapshotView, filters: AuditExportFilters) {
  const matchesScope = scopeMatcher(snapshot, filters);
  const from = filters.from ? Date.parse(filters.from) : -Infinity;
  const to = filters.to ? Date.parse(filters.to) : Infinity;
  return (snapshot.actions ?? [])
    .filter(action => {
      if (filters.entityType && action.entityType !== filters.entityType) return false;
      const time = Date.parse(action.timestamp);
      if (time < from || time > to) return false;
      return matchesScope(action);
    })
    .sort(
      (left, right) =>
        right.timestamp.localeCompare(left.timestamp) ||
        right.id.localeCompare(left.id),
    );
}
