import type {
  Milestone,
  MilestoneRequirement,
  PartInstance,
  ReadinessStatus,
  SnapshotView,
  ReadonlyData,
  DomainReference,
  QaFinding,
  QaResult,
  QaRetest,
  TestResultStatus,
  TestFinding,
} from "./types";

function hasOpenRisk(risks: SnapshotView["risks"], matches: (ref: ReadonlyData<DomainReference>) => boolean) {
  return risks.some(risk => risk.status !== "resolved" && risk.relatedTargets.some(matches));
}

export function derivePartInstanceReadiness(
  part: ReadonlyData<PartInstance>,
  snapshot: SnapshotView,
  relatedTasks: SnapshotView["tasks"] = snapshot.tasks.filter((task) => task.partInstanceIds.includes(part.id)),
): ReadinessStatus {
  const taskIds = new Set(relatedTasks.map((task) => task.id));
  const targetsInstanceOrTask = (ref: ReadonlyData<DomainReference>) =>
    (ref.kind === "part-instance" && ref.id === part.id) ||
    (ref.kind === "task" && taskIds.has(ref.id));
  const targetsPart = (refs: readonly ReadonlyData<DomainReference>[]) =>
    refs.some(ref => targetsInstanceOrTask(ref) ||
      (ref.kind === "part-definition" && ref.id === part.partDefinitionId));

  // Risks block specific instances and their tasks. Findings can also cover a definition.
  if (hasOpenRisk(snapshot.risks, targetsInstanceOrTask)) return "blocked";
  type Finding = ReadonlyData<QaFinding | TestFinding>;
  const qaFindings = snapshot.qaFindings.filter(finding => targetsPart(finding.targetRefs));
  const testFindings = snapshot.testFindings.filter(finding => targetsPart(finding.targetRefs));
  const isOpen = (finding: Finding) => finding.status !== "resolved";
  if (qaFindings.some(isOpen) || testFindings.some(isOpen)) return "blocked";

  const revision = snapshot.partDefinitions.find(definition => definition.id === part.partDefinitionId)?.revision;
  const inspectedCurrentPart = (evidence: Pick<ReadonlyData<QaRetest>, "targetRevisions" | "inspectedPartInstanceIds">) =>
    revision !== undefined && evidence.targetRevisions?.[part.partDefinitionId] === revision &&
    evidence.inspectedPartInstanceIds?.includes(part.id) === true;

  type Verification = { id: string; order: number };
  function clearedByRetests(linked: readonly Finding[], source: Verification) {
    return linked.length > 0 && linked.every(finding =>
      finding.retests?.some(retest =>
        retest.result === "pass" && retest.supersedesId === source.id &&
        retest.verificationOrder !== undefined && retest.verificationOrder > source.order &&
        inspectedCurrentPart(retest),
      ),
    );
  }

  let latestQa: (Verification & { result: QaResult }) | undefined;
  for (const report of snapshot.qaReports) {
    if (report.status !== "reviewed" || report.reviewOrder === undefined ||
        !inspectedCurrentPart(report) || !targetsPart(report.targetRefs)) continue;
    if (!latestQa || report.reviewOrder > latestQa.order) {
      latestQa = { id: report.id, order: report.reviewOrder, result: report.result };
    }
  }

  let hasClearedFailure = false;
  if (latestQa?.result === "iteration-worthy" || latestQa?.result === "minor-fix") {
    const linked = qaFindings.filter(finding => finding.reportId === latestQa.id);
    if (!clearedByRetests(linked, latestQa)) {
      return latestQa.result === "iteration-worthy" ? "blocked" : "qa";
    }
    hasClearedFailure = true;
  }

  const latestTests = new Map<string, Verification & { status: TestResultStatus }>();
  for (const result of snapshot.testResults) {
    if (!result.createdAt || result.verificationOrder === undefined ||
        !inspectedCurrentPart(result) || !targetsPart(result.targetRefs)) continue;
    const latest = latestTests.get(result.title);
    if (!latest || result.verificationOrder > latest.order) {
      latestTests.set(result.title, { id: result.id, order: result.verificationOrder, status: result.status });
    }
  }
  let hasPass = latestQa?.result === "pass";
  for (const result of latestTests.values()) {
    if (result.status === "pass") hasPass = true;
    if (result.status !== "fail" && result.status !== "blocked") continue;
    const linked = testFindings.filter(finding => finding.testResultId === result.id);
    if (!clearedByRetests(linked, result)) return "blocked";
    hasClearedFailure = true;
  }

  // Clearing a finding removes the block but does not certify a fresh pass.
  if (hasClearedFailure) return "not-ready";
  if (hasPass) return "ready";
  return relatedTasks.some(task => task.status === "waiting-for-qa") ? "qa" : "not-ready";
}

function requirementSatisfied(requirement: ReadonlyData<MilestoneRequirement>, snapshot: SnapshotView): boolean {
  if (requirement.conditionType === "custom") return requirement.targetRefs.length > 0 && requirement.conditionValue.trim().toLowerCase() === "in_scope";
  return requirement.targetRefs.length > 0 && requirement.targetRefs.every((targetRef) => {
  if (requirement.conditionType === "iteration") {
    const match = requirement.conditionValue.trim().match(/^iteration\s*(?:([<>]=?|==|=)\s*)?(\d+)$/i);
    if (!match) return false;
    const target = targetRef.kind === "subsystem"
      ? snapshot.subsystems.find((item) => item.id === targetRef.id)
      : targetRef.kind === "mechanism"
        ? snapshot.mechanisms.find((item) => item.id === targetRef.id)
        : undefined;
    if (!target) return false;
    const operator = match[1] ?? "=";
    const expected = Number(match[2]);
    return operator === ">=" ? target.iteration >= expected
      : operator === ">" ? target.iteration > expected
        : operator === "<=" ? target.iteration <= expected
          : operator === "<" ? target.iteration < expected
            : target.iteration === expected;
  }
  const state = requirement.conditionValue.replace(/^state\s*=\s*/i, "").trim().toUpperCase().replace(/[^A-Z0-9_]/g, "_");
  if (targetRef.kind === "artifact") {
    const actual = snapshot.artifacts.find((item) => item.id === targetRef.id)?.status;
    return actual?.toUpperCase().replace(/-/g, "_") === state || (state === "COMPLETE" && actual === "published");
  }
  if (targetRef.kind === "part-instance") {
    const part = snapshot.partInstances.find((item) => item.id === targetRef.id);
    return part ? derivePartInstanceReadiness(part, snapshot).toUpperCase().replace(/-/g, "_") === state : false;
  }
  return false;
  });
}

export function deriveMilestoneReadiness(milestone: ReadonlyData<Milestone>, snapshot: SnapshotView): ReadinessStatus {
  const projectIds = new Set(milestone.projectIds);
  if (hasOpenRisk(snapshot.risks, ref =>
    (ref.kind === "milestone" && ref.id === milestone.id) ||
    (ref.kind === "project" && projectIds.has(ref.id)),
  )) return "blocked";
  const required = (snapshot.milestoneRequirements ?? []).filter((item) => item.milestoneId === milestone.id && item.required);
  const verificationCriteria = required.filter((item) =>
    !(item.conditionType === "custom" && item.conditionValue.trim().toLowerCase() === "in_scope"),
  );
  if (verificationCriteria.length === 0) return "not-ready";
  if (required.some((item) => !requirementSatisfied(item, snapshot))) return "not-ready";
  if (required.some((item) => item.targetRefs.some((ref) => ref.kind === "part-instance" && snapshot.partInstances.some((part) => part.id === ref.id && derivePartInstanceReadiness(part, snapshot) === "qa")))) return "qa";
  return "ready";
}
