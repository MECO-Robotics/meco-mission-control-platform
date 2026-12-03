import { z } from "zod";

const setup = z.enum(["A", "B"]);
const name = z.string().trim().min(1).max(160);
const trial = z.discriminatedUnion("status", [
  z.object({ setup, status: z.literal("measured"), value: z.number().finite() }).strict(),
  z.object({ setup, status: z.literal("excluded"), reason: z.string().trim().min(1).max(500) }).strict(),
]);

export const practiceComparisonSchema = z.object({
  drill: name,
  metric: name,
  unit: name,
  setupA: name,
  setupB: name,
  trials: z.array(trial).min(2).max(200),
  decision: z.enum(["A", "B", "retest"]),
  rationale: z.string().trim().min(1).max(2000),
}).strict().superRefine((comparison, context) => {
  if (comparison.setupA.toLowerCase() === comparison.setupB.toLowerCase()) {
    context.addIssue({ code: "custom", path: ["setupB"], message: "Give each configuration a distinct name." });
  }
  for (const key of ["A", "B"] as const) {
    if (!comparison.trials.some(run => run.setup === key && run.status === "measured")) {
      context.addIssue({ code: "custom", path: ["trials"], message: "Record a measured trial for each configuration." });
    }
  }
});

export type PracticeComparison = z.infer<typeof practiceComparisonSchema>;
