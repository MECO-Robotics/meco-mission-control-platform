import type { MemberRole, SnapshotView, TaskPriority, TaskStatus } from "../../domain/types";

export type RosterAvailabilityStatus = "available" | "at-risk" | "overloaded" | "unavailable";

export interface RosterInsightsTaskPreview {
  id: string;
  title: string;
  dueDate: string | null;
  priority: TaskPriority;
  projectId: string;
  projectName: string;
  status: TaskStatus;
}

export interface RosterAttendanceTotals {
  attendanceHoursLast7Days: number;
  attendanceHoursLast14Days: number;
  attendanceHoursLast30Days: number;
  attendanceSessionsLast30Days: number;
}

export interface RosterInsightsMember extends RosterAttendanceTotals {
  memberId: string;
  memberName: string;
  role: MemberRole;
  activeTaskCount: number;
  blockedTaskCount: number;
  waitingForQaTaskCount: number;
  overdueTaskCount: number;
  dueSoonTaskCount: number;
  estimatedOpenHours: number;
  remainingOpenHours: number;
  plannedWeeklyAttendanceHours: number;
  plannedAttendanceDays: ReadonlyArray<import("../../domain/types").PlannedAttendanceDay>;
  plannedAttendanceNotes: string;
  availabilityStatus: RosterAvailabilityStatus;
  topTasks: RosterInsightsTaskPreview[];
}

export interface RosterAttendanceTimelinePoint {
  date: string;
  totalHours: number;
  memberCount: number;
}

export interface RosterRecentAttendanceRecord {
  id: string;
  memberId: string;
  memberName: string;
  date: string;
  totalHours: number;
  activeTaskCount: number;
  availabilityStatus: RosterAvailabilityStatus;
}

export interface RosterInsightsSummary {
  memberCount: number;
  activeMemberCount: number;
  openTaskCount: number;
  overdueTaskCount: number;
  blockedTaskCount: number;
  waitingForQaTaskCount: number;
  unassignedTaskCount: number;
  overloadedMemberCount: number;
  unavailableMemberCount: number;
  plannedWeeklyAttendanceHours: number;
  attendanceHoursLast14Days: number;
  attendanceHoursLast30Days: number;
  noPlannedAttendanceWithTasksCount: number;
  noRecentAttendanceWithTasksCount: number;
}

export interface RosterInsightsResponse {
  summary: RosterInsightsSummary;
  members: RosterInsightsMember[];
  attendanceTimeline: RosterAttendanceTimelinePoint[];
  recentAttendance: RosterRecentAttendanceRecord[];
  generatedAt: string;
}

export type RosterInsightsSource = Pick<SnapshotView, "attendanceRecords" | "members" | "projects"> & {
  tasks: ReadonlyArray<Pick<SnapshotView["tasks"][number],
    "id" | "projectId" | "title" | "ownerId" | "assigneeIds" | "dueDate" |
    "priority" | "status" | "estimatedHours" | "actualHours" | "isBlocked"
  >>;
};
