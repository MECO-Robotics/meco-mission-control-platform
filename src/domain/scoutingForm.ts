import { matchKey } from "./scoutingMatch";
import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import type { SnapshotView, ReadonlyData } from "./types";

const id = z.string().trim().min(1).max(120);
const label = z.string().trim().min(1).max(80);
export const metricId = z.string().regex(/^metric-[a-f0-9]{24}$/);
export const metricDefinition = z
  .object({
    id: metricId,
    label,
    kind: z.enum(["count", "measurement"]),
    unit: label,
    definition: z.string().trim().min(1).max(250),
  })
  .strict();
export const frozenForm = z
  .object({
    id,
    title: label,
    metrics: z.array(metricDefinition).min(1).max(16),
  })
  .strict();
export const formPublication = z
  .object({
    operationId: id,
    previousId: id.nullable(),
    title: label,
    metrics: frozenForm.shape.metrics,
  })
  .strict();
export const scoutingFormRecord = frozenForm.extend({
  eventId: id,
  teamId: id,
  seasonId: id,
  previousId: id.nullable(),
  actorId: id,
  actorName: z.string(),
  at: z.iso.datetime(),
});
export type ScoutingForm = z.infer<typeof scoutingFormRecord>;
export type Publication = z.infer<typeof formPublication>;
export type Metric = z.infer<typeof metricDefinition>;

export function formScope(state: SnapshotView, eventId: string) {
  const event = state.milestones.find((e) => e.id === eventId);
  const projects = state.projects.filter(
    (p) =>
      event &&
      p.projectType === "robot" &&
      (event.projectIds.length
        ? event.projectIds.includes(p.id)
        : p.seasonId === event.seasonId),
  );
  const teamIds = new Set(projects.map((p) => p.teamId)),
    seasonIds = new Set(projects.map((p) => p.seasonId));
  if (
    event?.type !== "competition" ||
    teamIds.size !== 1 ||
    seasonIds.size !== 1
  )
    throw Object.assign(
      new Error("Choose a robot competition for one team and season."),
      { statusCode: 409 },
    );
  const teamId = projects[0].teamId,
    seasonId = projects[0].seasonId;
  if (
    state.scoutingForms?.some(
      (f) =>
        f.eventId === eventId &&
        (f.teamId !== teamId || f.seasonId !== seasonId),
    )
  )
    throw Object.assign(
      new Error(
        "Restore the original competition team and season to access its published forms.",
      ),
      { statusCode: 409 },
    );
  return { teamId, seasonId };
}
export function applyPublication(
  state: SnapshotView,
  eventId: string,
  cmd: Publication,
  actor: { id: string; name: string },
): ScoutingForm {
  const { teamId, seasonId } = formScope(state, eventId);
  const forms = state.scoutingForms ?? [];
  function fail(message: string): never {
    throw Object.assign(new Error(message), { statusCode: 409 });
  }
  const prior = forms.find((f) => f.id === cmd.operationId);
  if (prior) {
    if (
      prior.eventId === eventId &&
      prior.actorId === actor.id &&
      prior.title === cmd.title &&
      prior.previousId === cmd.previousId &&
      isDeepStrictEqual(prior.metrics, cmd.metrics)
    )
      return structuredClone(prior) as ScoutingForm;
    fail("This operation belongs to another publication.");
  }
  const current = forms.filter((f) => f.eventId === eventId).at(-1);
  if ((current?.id ?? null) !== cmd.previousId)
    fail("A new form was published. Refresh before editing.");
  if (
    new Set(cmd.metrics.map((m) => m.id)).size !== cmd.metrics.length ||
    new Set(cmd.metrics.map((m) => m.label.toLowerCase())).size !==
      cmd.metrics.length
  )
    fail("Choose distinct metric names and identities within the form.");
  const library = new Map(
    forms.flatMap((f) =>
      f.metrics.map((m) => [m.id, { metric: m, teamId: f.teamId }] as const),
    ),
  );
  for (const m of cmd.metrics) {
    const earlier = library.get(m.id);
    if (
      earlier &&
      (earlier.teamId !== teamId || !isDeepStrictEqual(earlier.metric, m))
    )
      fail(
        "A published metric definition is frozen. Create a new metric for a changed measure.",
      );
  }
  return {
    id: cmd.operationId,
    title: cmd.title,
    metrics: cmd.metrics,
    eventId,
    teamId,
    seasonId,
    previousId: cmd.previousId,
    actorId: actor.id,
    actorName: actor.name,
    at: new Date().toISOString(),
  };
}

export function formDesk(state: SnapshotView, eventId: string) {
  const scope = formScope(state, eventId);
  const forms = (state.scoutingForms ?? []).filter(
    (f) => f.teamId === scope.teamId,
  );
  const versions = forms.filter((f) => f.eventId === eventId);
  return {
    versions,
    library: forms.map((f) => ({
      id: f.id,
      title: f.title,
      event:
        state.milestones.find((e) => e.id === f.eventId)?.title ?? f.eventId,
      season:
        state.seasons.find((s) => s.id === f.seasonId)?.name ?? f.seasonId,
      metrics: f.metrics,
    })),
    readings: (state.scoutingSheets ?? [])
      .filter((s) => s.eventId === eventId && s.form)
      .flatMap((s) =>
        s.entries.flatMap((row) =>
          Object.entries(row.data.metrics ?? {}).map(([metric, value]) => ({
            version: s.form!.id,
            metric,
            value,
            team: row.data.team,
            match: row.data.match,
            matchKey: matchKey(row.data.match),
            scout: s.scoutName,
          })),
        ),
      ),
  };
}
export function validateMetricValues(
  form: ReadonlyData<z.infer<typeof frozenForm>> | undefined,
  status: string,
  values: Record<string, number> = {},
) {
  const fields = new Map(form?.metrics.map((m) => [m.id, m]));
  for (const [key, value] of Object.entries(values)) {
    const metric = fields.get(key);
    if (
      status !== "observed" ||
      !metric ||
      (metric.kind === "count" && (!Number.isInteger(value) || value < 0))
    )
      throw Object.assign(
        new Error(
          "A recorded value does not match the form issued to this worksheet.",
        ),
        { statusCode: 400 },
      );
  }
}

export function sourceMeasurements(
  form: ReadonlyData<z.infer<typeof frozenForm>> | undefined,
  values: Readonly<Record<string, number>> = {},
) {
  return (form?.metrics ?? []).flatMap(metric => {
    const value = values[metric.id];
    return value === undefined ? [] : [{ ...metric, value }];
  });
}
