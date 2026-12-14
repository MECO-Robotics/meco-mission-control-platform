import { buildMemberInsights, parseDateValue } from "./rosterInsightsMemberMetrics";
import type {
  RosterAttendanceTotals,
  RosterAvailabilityStatus,
  RosterInsightsResponse,
  RosterInsightsSource,
} from "./rosterInsightsTypes";

const MS_PER_DAY = 24 * 60 * 60 * 1000;

function summarizeAttendance(source: RosterInsightsSource, today: Date) {
  const tomorrow = new Date(today.getTime() + MS_PER_DAY);
  const day7Start = new Date(today.getTime() - 6 * MS_PER_DAY);
  const day14Start = new Date(today.getTime() - 13 * MS_PER_DAY);
  const day30Start = new Date(today.getTime() - 29 * MS_PER_DAY);
  const byMember = new Map<string, RosterAttendanceTotals>();
  for (const member of source.members) {
    byMember.set(member.id, {
      attendanceHoursLast7Days: 0,
      attendanceHoursLast14Days: 0,
      attendanceHoursLast30Days: 0,
      attendanceSessionsLast30Days: 0,
    });
  }
  const attendanceTimelineByDate = new Map<string, { totalHours: number; memberIds: Set<string> }>();
  const recent: Array<RosterInsightsSource["attendanceRecords"][number]> = [];
  for (const record of source.attendanceRecords) {
    const member = byMember.get(record.memberId);
    const date = parseDateValue(record.date);
    if (!member || !date || date >= tomorrow) continue;

    // Recent attendance is the last 30 sessions, even if they span more than 30 days.
    recent.push(record);
    if (date < day30Start) continue;
    if (date >= day7Start) member.attendanceHoursLast7Days += record.totalHours;
    if (date >= day14Start) member.attendanceHoursLast14Days += record.totalHours;
    member.attendanceHoursLast30Days += record.totalHours;
    member.attendanceSessionsLast30Days++;

    const key = date.toISOString().slice(0, 10);
    const bucket = attendanceTimelineByDate.get(key) ?? { totalHours: 0, memberIds: new Set<string>() };
    bucket.totalHours += record.totalHours;
    bucket.memberIds.add(record.memberId);
    attendanceTimelineByDate.set(key, bucket);
  }

  const attendanceTimeline = [...attendanceTimelineByDate.entries()]
    .map(([date, metric]) => ({
      date,
      totalHours: Number(metric.totalHours.toFixed(1)),
      memberCount: metric.memberIds.size,
    }))
    .sort((left, right) => right.date.localeCompare(left.date));

  return { byMember, attendanceTimeline, recent };
}

export function buildRosterInsights(source: RosterInsightsSource): RosterInsightsResponse {
  const now = new Date();
  const today = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()));
  const { byMember, attendanceTimeline, recent } = summarizeAttendance(source, today);
  const dueSoonEnd = new Date(today.getTime() + 7 * MS_PER_DAY);
  const openTasks = source.tasks.filter((task) => task.status !== "complete");
  const overdueTaskCount = openTasks.filter((task) => {
    const dueDate = parseDateValue(task.dueDate);
    return dueDate !== null && dueDate.getTime() < today.getTime();
  }).length;
  const blockedTaskCount = openTasks.filter(
    (task) => task.isBlocked,
  ).length;
  const waitingForQaTaskCount = openTasks.filter(
    (task) => task.status === "waiting-for-qa",
  ).length;
  const projectsById = new Map(source.projects.map((project) => [project.id, project] as const));

  const members = buildMemberInsights({
    members: source.members,
    attendance: byMember,
    openTasks,
    projectsById,
    today,
    dueSoonEnd,
  }).sort((left, right) => {
    const statusOrder: Record<RosterAvailabilityStatus, number> = {
      unavailable: 0,
      overloaded: 1,
      "at-risk": 2,
      available: 3,
    };

    const statusDelta = statusOrder[left.availabilityStatus] - statusOrder[right.availabilityStatus];
    if (statusDelta !== 0) {
      return statusDelta;
    }
    if (left.overdueTaskCount !== right.overdueTaskCount) {
      return right.overdueTaskCount - left.overdueTaskCount;
    }
    if (left.activeTaskCount !== right.activeTaskCount) {
      return right.activeTaskCount - left.activeTaskCount;
    }
    return left.memberName.localeCompare(right.memberName);
  });

  const membersById = new Map(members.map((member) => [member.memberId, member] as const));
  const recentAttendance = recent
    .sort((left, right) => right.date.localeCompare(left.date))
    .slice(0, 30)
    .map((record) => {
      const member = membersById.get(record.memberId);
      return {
        id: record.id,
        memberId: record.memberId,
        memberName: member?.memberName ?? "Unknown member",
        date: record.date,
        totalHours: record.totalHours,
        activeTaskCount: member?.activeTaskCount ?? 0,
        availabilityStatus: member?.availabilityStatus ?? "available",
      };
    });

  return {
    summary: {
      memberCount: members.length,
      activeMemberCount: members.filter((member) => member.activeTaskCount > 0).length,
      openTaskCount: openTasks.length,
      overdueTaskCount,
      blockedTaskCount,
      waitingForQaTaskCount,
      unassignedTaskCount: openTasks.filter(
        (task) => task.ownerId === null && task.assigneeIds.length === 0,
      ).length,
      overloadedMemberCount: members.filter((member) => member.availabilityStatus === "overloaded").length,
      unavailableMemberCount: members.filter((member) => member.availabilityStatus === "unavailable").length,
      plannedWeeklyAttendanceHours: Number(
        members.reduce((sum, member) => sum + member.plannedWeeklyAttendanceHours, 0).toFixed(1),
      ),
      attendanceHoursLast14Days: Number(
        members.reduce((sum, member) => sum + member.attendanceHoursLast14Days, 0).toFixed(1),
      ),
      attendanceHoursLast30Days: Number(
        members.reduce((sum, member) => sum + member.attendanceHoursLast30Days, 0).toFixed(1),
      ),
      noPlannedAttendanceWithTasksCount: members.filter(
        (member) => member.activeTaskCount > 0 && member.plannedWeeklyAttendanceHours <= 0.25,
      ).length,
      noRecentAttendanceWithTasksCount: members.filter(
        (member) => member.activeTaskCount > 0 && member.attendanceHoursLast14Days <= 0.25,
      ).length,
    },
    members,
    attendanceTimeline,
    recentAttendance,
    generatedAt: now.toISOString(),
  };
}
