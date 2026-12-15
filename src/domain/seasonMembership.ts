type SeasonMembership = {
  seasonId: string;
  activeSeasonIds?: readonly string[];
};

export function isActiveInSeason(membership: SeasonMembership, seasonId: string) {
  return Boolean(seasonId) && (membership.seasonId === seasonId || membership.activeSeasonIds?.includes(seasonId) === true);
}
