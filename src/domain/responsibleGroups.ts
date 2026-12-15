import { isActiveInSeason } from "./seasonMembership";
import type { MemberRole, ReadonlyData, ResponsibleGroup, SnapshotView } from "./types";

export function eligibleForPrimaryTeam(role: MemberRole) {
  return role === "student" || role === "lead";
}

type TeamSelection = Pick<ReadonlyData<ResponsibleGroup>, "seasonId" | "projectIds" | "memberIds" | "primaryMemberIds"> & { id?: string };

export function validateTeamSelection(snapshot: SnapshotView, selection: TeamSelection) {
  const { seasonId, projectIds, memberIds, primaryMemberIds } = selection;
  const projects = new Set(snapshot.projects.filter(project => project.seasonId === seasonId).map(project => project.id));
  const unverified = new Set(memberIds);
  const eligiblePrimaries = new Set<string>();
  for (const member of snapshot.members) {
    if (!unverified.has(member.id) || !isActiveInSeason(member, seasonId)) continue;
    unverified.delete(member.id);
    if (eligibleForPrimaryTeam(member.role)) eligiblePrimaries.add(member.id);
  }
  if (!snapshot.seasons.some(season => season.id === seasonId) ||
      projectIds.some(id => !projects.has(id)) || unverified.size > 0) {
    return { status: 400, message: "Teams must reference projects and members in the selected season." };
  }
  if (primaryMemberIds.some(id => !eligiblePrimaries.has(id))) {
    return { status: 400, message: "Primary team membership must be selected members who are students or student leads." };
  }
  if (selection.id) {
    const allowed = projectIds.length ? new Set(projectIds) : projects;
    if (snapshot.tasks.some(task => task.responsibleGroupId === selection.id && !allowed.has(task.projectId))) {
      return { status: 409, message: "Team changes cannot invalidate existing task ownership." };
    }
  }
  return null;
}

export function assignPrimaryTeams(
  groups: ResponsibleGroup[],
  members: SnapshotView["members"],
  preferred?: Pick<ResponsibleGroup, "id" | "primaryMemberIds">,
) {
  const students = new Map(members.filter(member => eligibleForPrimaryTeam(member.role)).map(member => [member.id, member]));
  const requested = new Set(preferred?.primaryMemberIds);
  type Choice = { groupId: string; primary: boolean };
  const seasons = new Map<string, Map<string, Choice>>();
  for (const group of groups) {
    if (group.isArchived) continue;
    const choices = seasons.get(group.seasonId) ?? new Map<string, Choice>();
    seasons.set(group.seasonId, choices);
    const primaryIds = new Set(group.primaryMemberIds);
    for (const id of group.memberIds) {
      const member = students.get(id);
      if (!member || !isActiveInSeason(member, group.seasonId)) continue;
      const previous = choices.get(id);
      const primary = primaryIds.has(id);
      // A requested transfer wins over an existing primary, then the first active membership.
      if (!previous || (primary && !previous.primary) || (preferred?.id === group.id && requested.has(id))) {
        choices.set(id, { groupId: group.id, primary });
      }
    }
  }

  return groups.map(group => {
    const choices = seasons.get(group.seasonId);
    return { ...group, primaryMemberIds: group.memberIds.filter(id => choices?.get(id)?.groupId === group.id) };
  });
}
