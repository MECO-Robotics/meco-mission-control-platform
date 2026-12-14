import type {
  RosterAttendanceTotals,
  RosterAvailabilityStatus,
  RosterInsightsMember,
  RosterInsightsSource,
  RosterInsightsTaskPreview,
} from "./rosterInsightsTypes";

export function parseDateValue(value: string | null) {
  if (value === null) return null;
  const calendarDateMatch = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (calendarDateMatch) {
    const parsed = new Date(`${value}T00:00:00.000Z`);
    if (Number.isNaN(parsed.getTime())) {
      return null;
    }

    if (parsed.toISOString().slice(0, 10) !== value) {
      return null;
    }

    return parsed;
  }

  const parsed = new Date(value);
  return Number.isNaN(parsed.getTime()) ? null : parsed;
}

function availabilityStatusFromMetrics(metrics: {
  activeTaskCount: number;
  plannedWeeklyAttendanceHours: number;
  overdueTaskCount: number;
  blockedTaskCount: number;
  remainingOpenHours: number;
}): RosterAvailabilityStatus {
  if (metrics.activeTaskCount > 0 && metrics.plannedWeeklyAttendanceHours <= 0.25) {
    return "unavailable";
  }

  if (
    metrics.overdueTaskCount >= 3 ||
    metrics.remainingOpenHours >= 28 ||
    (metrics.blockedTaskCount >= 3 && metrics.activeTaskCount >= 4)
  ) {
    return "overloaded";
  }

  if (
    metrics.overdueTaskCount >= 1 ||
    metrics.blockedTaskCount >= 1 ||
    (metrics.activeTaskCount >= 3 && metrics.plannedWeeklyAttendanceHours < 4)
  ) {
    return "at-risk";
  }

  return "available";
}

function sortTaskPreviews(left: RosterInsightsTaskPreview, right: RosterInsightsTaskPreview) {
  const leftDue = parseDateValue(left.dueDate)?.getTime() ?? Number.POSITIVE_INFINITY;
  const rightDue = parseDateValue(right.dueDate)?.getTime() ?? Number.POSITIVE_INFINITY;
  if (leftDue !== rightDue) {
    return leftDue - rightDue;
  }

  const priorityOrder = {
    critical: 0,
    high: 1,
    medium: 2,
    low: 3,
  } as const;
  const priorityDelta = priorityOrder[left.priority] - priorityOrder[right.priority];
  if (priorityDelta !== 0) {
    return priorityDelta;
  }

  return left.title.localeCompare(right.title);
}

export function buildMemberInsights(args: {
  members: RosterInsightsSource["members"];
  attendance: ReadonlyMap<string, RosterAttendanceTotals>;
  openTasks: RosterInsightsSource["tasks"];
  projectsById: Map<string, { id: string; name: string }>;
  today: Date;
  dueSoonEnd: Date;
}) {
  const tasksByMember = new Map<string, Array<typeof args.openTasks[number]>>();
  for (const task of args.openTasks) {
    for (const memberId of new Set([task.ownerId, ...task.assigneeIds])) {
      if (!memberId) continue;
      const bucket = tasksByMember.get(memberId) ?? [];
      bucket.push(task);
      tasksByMember.set(memberId, bucket);
    }
  }
  return args.members.map<RosterInsightsMember>((member) => {
    const assignedTasks = tasksByMember.get(member.id) ?? [];
    const topTasks = assignedTasks
      .map<RosterInsightsTaskPreview>((task) => ({
        id: task.id,
        title: task.title,
        dueDate: task.dueDate,
        priority: task.priority,
        projectId: task.projectId,
        projectName: args.projectsById.get(task.projectId)?.name ?? "Unknown project",
        status: task.status,
      }))
      .sort(sortTaskPreviews)
      .slice(0, 3);

    const overdueTaskCount = assignedTasks.filter((task) => {
      const dueDate = parseDateValue(task.dueDate);
      return dueDate !== null && dueDate.getTime() < args.today.getTime();
    }).length;

    const dueSoonTaskCount = assignedTasks.filter((task) => {
      const dueDate = parseDateValue(task.dueDate);
      if (!dueDate) {
        return false;
      }

      const time = dueDate.getTime();
      return time >= args.today.getTime() && time <= args.dueSoonEnd.getTime();
    }).length;

    const blockedTaskCount = assignedTasks.filter(
      (task) => task.isBlocked,
    ).length;
    const waitingForQaTaskCount = assignedTasks.filter(
      (task) => task.status === "waiting-for-qa",
    ).length;
    const estimatedOpenHours = assignedTasks.reduce((sum, task) => sum + task.estimatedHours, 0);
    const remainingOpenHours = assignedTasks.reduce(
      (sum, task) => sum + Math.max(0, task.estimatedHours - task.actualHours),
      0,
    );

    const attendance = args.attendance.get(member.id)!;
    const plannedWeeklyAttendanceHours = Number(
      Math.max(0, member.plannedWeeklyAttendanceHours ?? 0).toFixed(1),
    );
    return {
      memberId: member.id,
      memberName: member.name,
      role: member.role,
      activeTaskCount: assignedTasks.length,
      blockedTaskCount,
      waitingForQaTaskCount,
      overdueTaskCount,
      dueSoonTaskCount,
      estimatedOpenHours: Number(estimatedOpenHours.toFixed(1)),
      remainingOpenHours: Number(remainingOpenHours.toFixed(1)),
      attendanceHoursLast7Days: Number(attendance.attendanceHoursLast7Days.toFixed(1)),
      attendanceHoursLast14Days: Number(attendance.attendanceHoursLast14Days.toFixed(1)),
      attendanceHoursLast30Days: Number(attendance.attendanceHoursLast30Days.toFixed(1)),
      attendanceSessionsLast30Days: attendance.attendanceSessionsLast30Days,
      plannedWeeklyAttendanceHours,
      plannedAttendanceDays: member.plannedAttendanceDays ?? [],
      plannedAttendanceNotes: member.plannedAttendanceNotes ?? "",
      availabilityStatus: availabilityStatusFromMetrics({
        activeTaskCount: assignedTasks.length,
        plannedWeeklyAttendanceHours,
        overdueTaskCount,
        blockedTaskCount,
        remainingOpenHours,
      }),
      topTasks,
    };
  });
}
