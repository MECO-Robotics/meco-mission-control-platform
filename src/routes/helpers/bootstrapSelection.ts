import { reportFromQaReport } from "../../data/store/reportDerivations";
import type {
  ReadonlyData,
  AuditAction,
  MilestoneRequirement,
  SnapshotView,
  Report,
  QaRequest,
} from "../../domain/types";
import { normalizePmCadProvenance } from "../../domain/pmCadProvenance";
import { isTaskDependencySatisfied } from "../../domain/taskDependencyState";
import { isActiveInSeason } from "../../domain/seasonMembership";
import { partInstanceSubsystemId, partInstanceMechanismId } from "../../domain/partInstanceLocation";
import { deriveMilestoneReadiness, derivePartInstanceReadiness, indexPartReadiness } from "../../domain/readiness";

export interface BootstrapSelection {
  personId: string | null;
  seasonId: string | null;
  projectId: string | null;
}

function readScopedId(value: unknown) {
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : null;
}

// Keep all season projects for the project picker and findings, even when one project is active.
export function selectProjects(snapshot: SnapshotView, selection: BootstrapSelection) {
  const seasonScopedProjects = selection.seasonId
    ? snapshot.projects.filter((project) => project.seasonId === selection.seasonId)
    : snapshot.projects;
  const selectedProjectIsValid =
    selection.projectId !== null &&
    seasonScopedProjects.some((project) => project.id === selection.projectId);
  const activeProjectIds = new Set(
    (selectedProjectIsValid
      ? seasonScopedProjects.filter((project) => project.id === selection.projectId)
      : seasonScopedProjects
    ).map((project) => project.id),
  );
  return { seasonScopedProjects, activeProjectIds, selectedProjectIsValid };
}

export function selectReports(snapshot: SnapshotView, activeProjectIds: ReadonlySet<string>) {
  return [
    ...snapshot.qaReports.filter(report => activeProjectIds.has(report.projectId))
      .map(report => reportFromQaReport(undefined, report, { includePhoto: false })),
    ...snapshot.teamReports.filter((report) => activeProjectIds.has(report.projectId)).map((report) => {
      const { photoUrl: _photoUrl, ...withoutPhoto } = report;
      return withoutPhoto;
    }),
  ].filter((report): report is ReadonlyData<Report> => report !== null);
}

function parseDateMs(value: string | null) {
  if (value === null) return null;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : null;
}

function isSeasonScopedByProjectLinks(args: {
  selectedSeasonId: string | null;
  recordSeasonId?: string;
  projectIds: readonly string[];
  activeProjectIds: Set<string>;
}) {
  if (!args.selectedSeasonId) {
    return true;
  }

  if (args.recordSeasonId) {
    return args.recordSeasonId === args.selectedSeasonId;
  }

  return (
    args.projectIds.length > 0 &&
    args.projectIds.some((projectId) => args.activeProjectIds.has(projectId))
  );
}

export function selectTaskScope(snapshot: SnapshotView, selection: BootstrapSelection) {
  const projects = selectProjects(snapshot, selection);
  const { activeProjectIds } = projects;
  const scopedSubsystems = snapshot.subsystems.filter(subsystem => activeProjectIds.has(subsystem.projectId));
  const scopedSubsystemIds = new Set(scopedSubsystems.map((subsystem) => subsystem.id));
  const scopedTasks = snapshot.tasks.filter(
    (task) =>
      activeProjectIds.has(task.projectId) &&
      (!task.subsystemIds.length || task.subsystemIds.some((subsystemId) => scopedSubsystemIds.has(subsystemId))),
  );
  return { ...projects, scopedSubsystems, scopedSubsystemIds, scopedTasks, selectedSeasonId: selection.seasonId };
}

type TaskScope = ReturnType<typeof selectTaskScope>;

export function selectRosterSource(snapshot: SnapshotView, selection: BootstrapSelection, scope: TaskScope) {
  const { selectedSeasonId } = scope;
  const selectedSeason = selectedSeasonId
    ? snapshot.seasons.find((season) => season.id === selectedSeasonId) ?? null
    : null;
  const scopedMembers = selectedSeasonId
    ? snapshot.members.filter((member) => isActiveInSeason(member, selectedSeasonId))
    : snapshot.members;
  const scopedMemberIds = new Set(scopedMembers.map((member) => member.id));
  const seasonStart = parseDateMs(selectedSeason?.startDate ?? null);
  const seasonEnd = parseDateMs(selectedSeason?.endDate ?? null);
  const scopedAttendanceRecords = snapshot.attendanceRecords.filter((record) => {
    if (selection.personId !== null && record.memberId !== selection.personId) {
      return false;
    }

    if (selectedSeasonId && !scopedMemberIds.has(record.memberId)) {
      return false;
    }

    if (selectedSeason) {
      const attendanceDate = parseDateMs(record.date);
      if (attendanceDate === null || seasonStart === null || seasonEnd === null) {
        return false;
      }

      return attendanceDate >= seasonStart && attendanceDate <= seasonEnd;
    }

    return true;
  });
  return {
    members: scopedMembers,
    attendanceRecords: scopedAttendanceRecords,
    projects: scope.seasonScopedProjects,
    tasks: scope.scopedTasks,
  };
}

export function selectDependencyScope(snapshot: SnapshotView, scope: TaskScope) {
  const { activeProjectIds, selectedProjectIsValid, selectedSeasonId, scopedSubsystemIds, scopedTasks } = scope;
  const scopedTaskIds = new Set(scopedTasks.map((task) => task.id));
  const scopedMechanisms = snapshot.mechanisms
    .filter((mechanism) => scopedSubsystemIds.has(mechanism.subsystemId));
  const scopedMechanismIds = new Set(scopedMechanisms.map((mechanism) => mechanism.id));
  const scopedPartInstances = snapshot.partInstances
    .filter(
      (partInstance) =>
        scopedSubsystemIds.has(partInstanceSubsystemId(partInstance) ?? "") &&
        (!partInstanceMechanismId(partInstance) || scopedMechanismIds.has(partInstanceMechanismId(partInstance)!)),
    );
  const scopedPartInstanceIds = new Set(
    scopedPartInstances.map((partInstance) => partInstance.id),
  );
  const scopedMilestones = snapshot.milestones.filter((milestone) => {
    const milestoneProjectIds = milestone.projectIds ?? [];
    if (
      !isSeasonScopedByProjectLinks({
        selectedSeasonId,
        recordSeasonId: milestone.seasonId,
        projectIds: milestoneProjectIds,
        activeProjectIds,
      })
    ) {
      return false;
    }

    return milestoneProjectIds.length === 0
      ? true
      : milestoneProjectIds.some((projectId) => activeProjectIds.has(projectId));
  });
  const scopedMilestoneIds = new Set(scopedMilestones.map((milestone) => milestone.id));
  const targets = { task: scopedTaskIds, milestone: scopedMilestoneIds, "part-instance": scopedPartInstanceIds };
  const waitingTaskIds = new Set<string>();
  const scopedTaskDependencies = snapshot.taskDependencies.filter(edge => {
    if (!scopedTaskIds.has(edge.taskId)) return false;
    // A prerequisite can be satisfied outside the selected project. Keep hidden blockers actionable.
    const waiting = !isTaskDependencySatisfied(edge, snapshot);
    if (waiting) waitingTaskIds.add(edge.taskId);
    return (!selectedSeasonId && !selectedProjectIsValid) || waiting || targets[edge.kind].has(edge.refId);
  });
  return {
    scopedTaskIds, scopedTaskDependencies, waitingTaskIds,
    scopedMechanisms, scopedMechanismIds, scopedPartInstances, scopedPartInstanceIds,
    scopedMilestones, scopedMilestoneIds,
  };
}

export function buildBootstrapResponse(
  snapshot: SnapshotView,
  selection: BootstrapSelection,
) {
  const scope = selectTaskScope(snapshot, selection);
  const { selectedSeasonId, seasonScopedProjects, activeProjectIds, scopedSubsystems, scopedSubsystemIds, scopedTasks } = scope;
  const { members, attendanceRecords } = selectRosterSource(snapshot, selection, scope);
  const {
    scopedTaskIds, scopedTaskDependencies, waitingTaskIds,
    scopedMechanisms, scopedMechanismIds, scopedPartInstances, scopedPartInstanceIds,
    scopedMilestones, scopedMilestoneIds,
  } = selectDependencyScope(snapshot, scope);
  const scopedSeasons = selectedSeasonId
    ? snapshot.seasons.filter((season) => season.id === selectedSeasonId)
    : snapshot.seasons;
  const activeProjectTypes = new Set(seasonScopedProjects.filter((project) => activeProjectIds.has(project.id)).map((project) => project.projectType));
  const scopedWorkTypes = snapshot.workTypes.filter((workType) => activeProjectTypes.has(workType.projectType));
  const scopedWorkTypeIds = new Set(scopedWorkTypes.map((workType) => workType.id));
  const scopedResponsibleGroups = snapshot.responsibleGroups
    .filter((group) =>
      (!selectedSeasonId || group.seasonId === selectedSeasonId) &&
      (group.projectIds.length === 0 || group.projectIds.some((projectId) => activeProjectIds.has(projectId))),
    )
    .map((group) => ({ ...group, workTypeIds: group.workTypeIds.filter((workTypeId) => scopedWorkTypeIds.has(workTypeId)) }));
  const scopedWorkstreams = snapshot.workstreams.filter((workstream) =>
    activeProjectIds.has(workstream.projectId),
  );
  const scopedPartDefinitions = (selectedSeasonId
    ? snapshot.partDefinitions.filter((partDefinition) =>
        isActiveInSeason(partDefinition, selectedSeasonId),
      )
    : snapshot.partDefinitions).map(normalizePmCadProvenance);
  const scopedArtifacts = snapshot.artifacts.filter((artifact) =>
    activeProjectIds.has(artifact.projectId),
  );
  const readiness = indexPartReadiness(snapshot);
  const scopedMeetings = snapshot.meetings.filter((meeting) => {
    const meetingProjectIds = meeting.projectIds ?? [];
    if (
      !isSeasonScopedByProjectLinks({
        selectedSeasonId,
        recordSeasonId: meeting.seasonId,
        projectIds: meetingProjectIds,
        activeProjectIds,
      })
    ) {
      return false;
    }

    return meetingProjectIds.length === 0
      ? true
      : meetingProjectIds.some((projectId) => activeProjectIds.has(projectId));
  });
  const scopedEvents = snapshot.events.filter((event) =>
    (!selectedSeasonId || event.seasonId === selectedSeasonId) &&
    (event.projectIds.length === 0 || event.projectIds.some((projectId) => activeProjectIds.has(projectId))),
  );
  const scopedMilestoneRequirements = (snapshot.milestoneRequirements ?? []).filter((requirement) => {
    if (!scopedMilestoneIds.has(requirement.milestoneId)) {
      return false;
    }

    return requirement.targetRefs.length > 0 && requirement.targetRefs.every((ref) => {
      switch (ref.kind) {
        case "project": return activeProjectIds.has(ref.id);
        case "subsystem": return scopedSubsystemIds.has(ref.id);
        case "mechanism": return scopedMechanismIds.has(ref.id);
        case "artifact": return scopedArtifacts.some((artifact) => artifact.id === ref.id);
        case "part-instance": return scopedPartInstanceIds.has(ref.id);
        default: return true;
      }
    });
  });
  const scopedTasksById = new Map(scopedTasks.map((task) => [task.id, task] as const));
  const scopedWorkLogs = snapshot.workLogs.filter(
    (workLog) =>
      scopedTaskIds.has(workLog.taskId) &&
      (selection.personId === null || workLog.participantIds.includes(selection.personId)),
  );
  const scopedPurchaseItems = snapshot.purchaseItems.filter(
    (item) => {
      const task = item.taskId ? scopedTasksById.get(item.taskId) : undefined;
      const itemInProjectScope = task ? scopedTasksById.has(task.id) : Boolean(item.projectId && activeProjectIds.has(item.projectId));
      return itemInProjectScope && (selection.personId === null || [task?.requestedById, task?.ownerId, ...(task?.assigneeIds ?? [])].includes(selection.personId));
    },
  );
  const isProjectScoped = selection.projectId !== null;
  const scopedQaRequests = (snapshot.qaRequests ?? []).filter((request: ReadonlyData<QaRequest>) => {
    const isTaskInScope = request.targetRefs.some((ref) => ref.kind === "task" && scopedTaskIds.has(ref.id)) || !isProjectScoped;
    const isPersonInScope =
      selection.personId === null ||
      request.mentorId === selection.personId ||
      request.requestedById === selection.personId;
    return isTaskInScope && isPersonInScope;
  });
  const scopedTestResults = snapshot.testResults.filter((result) => activeProjectIds.has(result.projectId));
  const scopedRisks = snapshot.risks.filter((risk) => {
    if (!activeProjectIds.has(risk.projectId)) return false;
    if (risk.mitigationTaskId && !scopedTaskIds.has(risk.mitigationTaskId)) {
      return false;
    }

    return true;
  });
  const scopedActions = (snapshot.actions ?? [])
    .filter((action) => {
      const actionProjectIds =
        action.projectIds && action.projectIds.length > 0
          ? action.projectIds
          : action.projectId
            ? [action.projectId]
            : [];
      if (
        actionProjectIds.length > 0 &&
        !actionProjectIds.some((projectId) => activeProjectIds.has(projectId))
      ) {
        return false;
      }

      const requiresExistingScopeEntities = action.operation !== "delete";

      if (requiresExistingScopeEntities && action.taskId && !scopedTaskIds.has(action.taskId)) {
        return false;
      }

      if (
        requiresExistingScopeEntities &&
        action.subsystemId &&
        !scopedSubsystemIds.has(action.subsystemId)
      ) {
        return false;
      }

      if (
        selection.personId &&
        action.actorMemberId !== selection.personId &&
        !action.memberIds.includes(selection.personId)
      ) {
        return false;
      }

      return true;
    })
    .sort((left, right) => right.timestamp.localeCompare(left.timestamp));
  return {
    seasons: scopedSeasons,
    projects: seasonScopedProjects,
    workTypes: scopedWorkTypes,
    responsibleGroups: scopedResponsibleGroups,
    workstreams: scopedWorkstreams,
    vendors: snapshot.vendors,
    members,
    subsystems: scopedSubsystems.map(normalizePmCadProvenance),
    mechanisms: scopedMechanisms.map(normalizePmCadProvenance),
    materials: snapshot.materials,
    materialTransactions: snapshot.materialTransactions,
    artifacts: scopedArtifacts,
    partDefinitions: scopedPartDefinitions,
    partInstances: scopedPartInstances.map((partInstance) => ({
      ...normalizePmCadProvenance(partInstance),
      readinessStatus: derivePartInstanceReadiness(partInstance, snapshot, readiness),
    })),
    milestones: scopedMilestones.map((milestone) => ({
      ...milestone,
      readinessStatus: deriveMilestoneReadiness(milestone, snapshot),
    })),
    milestoneRequirements: scopedMilestoneRequirements as MilestoneRequirement[],
    reports: selectReports(snapshot, activeProjectIds),
    qaRequests: scopedQaRequests,
    qaFindings: snapshot.qaFindings.filter((finding) => activeProjectIds.has(finding.projectId)),
    testResults: scopedTestResults.map((result) => ({ ...result, ...(result.verificationOrder === undefined || result.targetRevisions === undefined || result.inspectedPartInstanceIds === undefined ? { needsReverification: true } : {}) })),
    testFindings: snapshot.testFindings.filter((finding) => activeProjectIds.has(finding.projectId)),
    designIterations: snapshot.designIterations.filter((iteration) => activeProjectIds.has(iteration.projectId)),
    risks: scopedRisks,
    tasks: scopedTasks.map((task) => ({
        id: task.id,
        ...(task.completionScopeReviewOrder !== undefined ? { completionScopeReviewOrder: task.completionScopeReviewOrder } : {}),
        ...(task.createdAt ? { createdAt: task.createdAt } : {}),
        ...(task.serialNumber !== undefined ? { serialNumber: task.serialNumber } : {}),
        ...(task.serial !== undefined ? { serial: task.serial } : {}),
        projectId: task.projectId,
        workTypeId: task.workTypeId,
        responsibleGroupId: task.responsibleGroupId,
        workstreamIds: task.workstreamIds,
        title: task.title,
        summary: task.summary,
        ...(task.photoUrl !== undefined ? { photoUrl: task.photoUrl } : {}),
        subsystemIds: task.subsystemIds,
        mechanismIds: task.mechanismIds,
        partInstanceIds: task.partInstanceIds,
        scheduleRefs: task.scheduleRefs,
        requestedById: task.requestedById,
        ownerId: task.ownerId,
        assigneeIds: task.assigneeIds,
        mentorId: task.mentorId,
        startDate: task.startDate,
        dueDate: task.dueDate,
        priority: task.priority,
        status: task.status,
        checklistItems: task.checklistItems,
        estimatedHours: task.estimatedHours,
        actualHours: task.actualHours,
        requiresDocumentation: task.requiresDocumentation,
        manufacturingDetails: task.manufacturingDetails,
        isBlocked: task.isBlocked ?? false,
        isWaitingOnDependency: task.status !== "complete" && waitingTaskIds.has(task.id),
      })),
    taskDependencies: scopedTaskDependencies,
    workLogs: scopedWorkLogs,
    meetings: scopedMeetings,
    events: scopedEvents,
    attendanceRecords,
    manufacturingProcesses: snapshot.manufacturingProcesses,
    purchaseItems: scopedPurchaseItems,
    actions: scopedActions as ReadonlyData<AuditAction[]>,
  };
}

export function readBootstrapSelection(query: unknown): BootstrapSelection {
  const candidate = query as {
    personId?: unknown;
    seasonId?: unknown;
    projectId?: unknown;
  } | null;

  return {
    personId: readScopedId(candidate?.personId),
    seasonId: readScopedId(candidate?.seasonId),
    projectId: readScopedId(candidate?.projectId),
  };
}
