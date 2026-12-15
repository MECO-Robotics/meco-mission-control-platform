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

type Task = RosterInsightsSource["tasks"][number];
type RankedTask = { task: Task; due: number };
const priorityOrder = { critical: 0, high: 1, medium: 2, low: 3 } as const;

function compareTasks(left: RankedTask, right: RankedTask) {
  if (left.due !== right.due) return left.due - right.due;
  return priorityOrder[left.task.priority] - priorityOrder[right.task.priority] ||
    left.task.title.localeCompare(right.task.title);
}

function taskCounts(tasks: RankedTask[], today: number) {
  let overdueTaskCount = 0;
  let blockedTaskCount = 0;
  let waitingForQaTaskCount = 0;
  for (const { task, due } of tasks) {
    if (due < today) overdueTaskCount++;
    if (task.isBlocked) blockedTaskCount++;
    if (task.status === "waiting-for-qa") waitingForQaTaskCount++;
  }
  return { overdueTaskCount, blockedTaskCount, waitingForQaTaskCount };
}

export function buildMemberInsights(
  source: RosterInsightsSource,
  attendanceByMember: ReadonlyMap<string, RosterAttendanceTotals>,
  today: Date,
  dueSoonEnd: Date,
) {
  const projects = new Map(source.projects.map(project => [project.id, project.name]));
  const openTasks: RankedTask[] = [];
  const tasksByMember = new Map<string, RankedTask[]>();
  let unassignedTaskCount = 0;
  for (const task of source.tasks) {
    if (task.status === "complete") continue;
    const ranked = { task, due: parseDateValue(task.dueDate)?.getTime() ?? Infinity };
    openTasks.push(ranked);
    if (task.ownerId === null && task.assigneeIds.length === 0) unassignedTaskCount++;
    for (const memberId of new Set([task.ownerId, ...task.assigneeIds])) {
      if (!memberId) continue;
      const bucket = tasksByMember.get(memberId) ?? [];
      bucket.push(ranked);
      tasksByMember.set(memberId, bucket);
    }
  }

  const start = today.getTime();
  const end = dueSoonEnd.getTime();
  const members = source.members.map<RosterInsightsMember>((member) => {
    const assignedTasks = tasksByMember.get(member.id) ?? [];
    const counts = taskCounts(assignedTasks, start);
    let dueSoonTaskCount = 0;
    let estimatedOpenHours = 0;
    let remainingOpenHours = 0;
    for (const { task, due } of assignedTasks) {
      if (due >= start && due <= end) dueSoonTaskCount++;
      estimatedOpenHours += task.estimatedHours;
      remainingOpenHours += Math.max(0, task.estimatedHours - task.actualHours);
    }
    const topTasks = assignedTasks.sort(compareTasks).slice(0, 3)
      .map<RosterInsightsTaskPreview>(({ task }) => ({
        id: task.id,
        title: task.title,
        dueDate: task.dueDate,
        priority: task.priority,
        projectId: task.projectId,
        projectName: projects.get(task.projectId) ?? "Unknown project",
        status: task.status,
      }));

    const attendance = attendanceByMember.get(member.id)!;
    const plannedWeeklyAttendanceHours = Number(
      Math.max(0, member.plannedWeeklyAttendanceHours ?? 0).toFixed(1),
    );
    return {
      memberId: member.id,
      memberName: member.name,
      role: member.role,
      activeTaskCount: assignedTasks.length,
      ...counts,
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
        ...counts,
        remainingOpenHours,
      }),
      topTasks,
    };
  });
  return {
    members,
    taskSummary: { openTaskCount: openTasks.length, unassignedTaskCount, ...taskCounts(openTasks, start) },
  };
}
