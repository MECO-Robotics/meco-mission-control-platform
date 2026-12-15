import { tasksByTarget } from "./taskTargets";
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

export function indexPartReadiness(snapshot: SnapshotView) {
  return {
    tasksByInstance: tasksByTarget(snapshot.tasks, "partInstanceIds"),
    revisions: new Map(snapshot.partDefinitions.map(definition => [definition.id, definition.revision])),
  };
}

export function derivePartInstanceReadiness(
  part: ReadonlyData<PartInstance>,
  snapshot: SnapshotView,
  index?: ReturnType<typeof indexPartReadiness>,
): ReadinessStatus {
  const relatedTasks = index ? index.tasksByInstance.get(part.id) ?? []
    : snapshot.tasks.filter((task) => task.partInstanceIds.includes(part.id));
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

  const revision = index ? index.revisions.get(part.partDefinitionId)
    : snapshot.partDefinitions.find(definition => definition.id === part.partDefinitionId)?.revision;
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

type Requirement = ReadonlyData<MilestoneRequirement>;
type Target = ReadonlyData<DomainReference>;

function targetIteration(snapshot: SnapshotView, target: Target) {
  switch (target.kind) {
    case "subsystem": return snapshot.subsystems.find(item => item.id === target.id)?.iteration;
    case "mechanism": return snapshot.mechanisms.find(item => item.id === target.id)?.iteration;
    case "part-instance": {
      const part = snapshot.partInstances.find(item => item.id === target.id);
      return snapshot.partDefinitions.find(item => item.id === part?.partDefinitionId)?.iteration;
    }
  }
}

function matchesIteration(actual: number | undefined, condition: string) {
  const match = condition.trim().match(/^iteration\s*(?:([<>]=?|==|=)\s*)?(\d+)$/i);
  if (!match || actual === undefined) return false;
  const expected = Math.max(1, Number(match[2]));
  if (!Number.isFinite(expected)) return false;
  switch (match[1]) {
    case ">=": return actual >= expected;
    case ">": return actual > expected;
    case "<=": return actual <= expected;
    case "<": return actual < expected;
    default: return actual === expected;
  }
}

function normalizeState(value: string) {
  return value.trim().toUpperCase().replace(/[^A-Z0-9_]/g, "_");
}

export function matchesMilestoneCondition(snapshot: SnapshotView, requirement: Requirement, target: Target) {
  const { conditionType, conditionValue } = requirement;
  if (conditionType === "custom") return conditionValue.trim().toLowerCase() === "in_scope";
  if (conditionType === "iteration") return matchesIteration(targetIteration(snapshot, target), conditionValue);

  const expected = normalizeState(conditionValue.replace(/^state\s*=\s*/i, ""));
  if (target.kind === "artifact") {
    const status = snapshot.artifacts.find(item => item.id === target.id)?.status;
    if (!status) return false;
    return normalizeState(status) === expected ||
      (status === "published" && (expected === "COMPLETE" || expected === "QA_PASSED"));
  }
  if (target.kind !== "part-instance") return false;
  const part = snapshot.partInstances.find(item => item.id === target.id);
  return Boolean(part && normalizeState(derivePartInstanceReadiness(part, snapshot)) === expected);
}

export function deriveMilestoneReadiness(milestone: ReadonlyData<Milestone>, snapshot: SnapshotView): ReadinessStatus {
  const projectIds = new Set(milestone.projectIds);
  if (hasOpenRisk(snapshot.risks, ref =>
    (ref.kind === "milestone" && ref.id === milestone.id) ||
    (ref.kind === "project" && projectIds.has(ref.id)),
  )) return "blocked";

  let hasVerification = false;
  const partIds = new Set<string>();
  for (const requirement of snapshot.milestoneRequirements ?? []) {
    if (requirement.milestoneId !== milestone.id || !requirement.required) continue;
    if (!requirement.targetRefs.length) return "not-ready";
    if (requirement.conditionType !== "custom") hasVerification = true;
    for (const ref of requirement.targetRefs) {
      if (!matchesMilestoneCondition(snapshot, requirement, ref)) return "not-ready";
      if (ref.kind === "part-instance") partIds.add(ref.id);
    }
  }
  if (!hasVerification) return "not-ready";
  if (partIds.size && snapshot.partInstances.some(part =>
    partIds.has(part.id) && derivePartInstanceReadiness(part, snapshot) === "qa"
  )) return "qa";
  return "ready";
}
